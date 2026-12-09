//! veldrad : service d'arrière-plan de Veldra.
//!
//! Il tourne en permanence, même quand la fenêtre est fermée : il garde le
//! nœud DHT connecté et répond au client graphique par l'API locale.
//!
//! Utilisation :
//!   veldrad run        lance le service (c'est ce que fait le démarrage auto)
//!   veldrad install    inscrit le service au démarrage du PC et le lance
//!   veldrad uninstall  retire le démarrage automatique et arrête le service
//!   veldrad stop       arrête le service en cours (il repartira au prochain
//!                      démarrage du PC)
//!   veldrad status     affiche l'état du service en cours
//!   veldrad build-id   affiche le numéro de cette version
//!   veldrad cle-createur  crée une clé de créateur (à faire une seule fois)
//!   veldrad relais-…   pilotage d'un relais sur un serveur (voir `relais`)
//!   veldrad jeton      jeton de la connexion directe d'un conteneur Docker
//!                      (voir `direct`)

mod api;
mod arrivals;
mod autostart;
mod bencode;
mod calendar;
mod cast;
mod catalogue;
mod compat;
mod creator_mail;
mod destination;
mod direct;
mod disk_sleep;
mod enrich;
mod health;
mod home;
mod import;
mod lan;
mod maketorrent;
mod mediainfo;
mod messaging;
mod meta;
mod nfo;
mod node;
mod peer_search;
mod peers;
mod pick;
mod portmap;
mod proposals;
mod pseudos;
mod quic;
mod quotas;
mod relay;
mod release_name;
mod rendezvous;
mod rescan;
mod resources;
mod reviews;
mod safe_http;
mod scan;
mod seedbox;
mod seen_relays;
mod server;
mod sharers;
mod shares;
mod shop;
mod startup;
mod subtitles;
#[cfg(test)]
mod testdata;
mod tmdb;
mod torrent;
mod torrent_maker;
mod torznab;
mod trailer;
mod update;
mod vpn;
mod wants;
mod web_page;

use std::process::ExitCode;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use catalogue::Catalogue;
use veldra_core::identity::load_or_create;
use veldra_core::settings::Settings;
use veldra_core::{local_api, paths};

/// Les sources du catalogue sont relues toutes les 6 heures.
/// Fréquence à laquelle on vérifie si une relecture des sources est due.
const CHECK_SOURCES: Duration = Duration::from_secs(3600);

fn main() -> ExitCode {
    let command = std::env::args().nth(1).unwrap_or_else(|| "run".into());
    let result = match command.as_str() {
        "run" => run(),
        "install" => std::env::current_exe().and_then(|exe| autostart::install(&exe)),
        "uninstall" => autostart::uninstall(),
        "disable" => autostart::disable(),
        "start" => std::env::current_exe().and_then(|exe| autostart::start(&exe)),
        "status" => status(),
        "stop" => stop(),
        "relance" => {
            // Après une mise à jour sous Windows : l'ancien service libère le port.
            std::thread::sleep(std::time::Duration::from_secs(4));
            run()
        }
        "relais-etat" | "relais-config" | "relais-ports" | "relais-torznab" | "relais-seance"
        | "relais-maj" | "relais-cle-export" | "relais-cle-import" | "relais-compte"
        | "relais-page-web" => relay::command(&command),
        "jeton" => direct::listen::print_token(),
        "build-id" => {
            println!("{}", veldra_core::release::BUILD);
            Ok(())
        }
        "cle-createur" => {
            let id = veldra_core::Identity::generate();
            println!(
                "Clé privée (à garder secrète, hors ligne) : {}",
                hex::encode(id.secret_bytes())
            );
            println!(
                "Clé publique (à écrire dans crates/veldra-core/createur.pub) : {}",
                id.public_key_hex()
            );
            Ok(())
        }
        _ => {
            eprintln!(
                "commande inconnue : {command} (run, start, stop, install, disable, uninstall, status, build-id, jeton, cle-createur)"
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("veldrad : {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> std::io::Result<()> {
    // Le port de l'API sert de verrou : s'il est pris, un service tourne déjà.
    let server = match api::bind() {
        Ok(server) => server,
        Err(_) if local_api::fetch_status().is_ok() => {
            eprintln!("veldrad : un service est déjà en cours, rien à faire.");
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    startup::watchdog();
    let token = local_api::load_or_create_token()?;
    let api = api::serve_early(server, token);
    // Conteneur Docker : l'application s'y connecte en direct (sans SSH).
    if relay::active() {
        direct::listen::start();
        web_page::start();
    }
    let settings = Settings::load();
    disk_sleep::configure(&settings.disk_sleep);
    vpn::init(&settings.network.vpn_interface);
    startup::step("port ouvert par le VPN");
    vpn::natpmp::startup(&settings.network);

    startup::step("catalogue");
    let catalogue_path = paths::data_dir().join("catalogue.sqlite3");
    let catalogue = Catalogue::open(&catalogue_path).map_err(std::io::Error::other)?;
    let readers = catalogue::Readers::open(&catalogue_path).map_err(std::io::Error::other)?;
    // Recherches et relevés de santé demandés par les autres Veldra.
    peer_search::init(catalogue::Readers::open(&catalogue_path).map_err(std::io::Error::other)?);
    // Les anciennes versions ajoutaient des fiches de démonstration : on les retire.
    if let Err(e) = catalogue.remove_demo() {
        eprintln!("nettoyage du catalogue : {e}");
    }

    startup::step("moteur torrent");
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all().thread_name("veldra-torrent");
    // Serveur en mode petit NAS : moins de fils (Réglages › Serveur).
    if let Some(n) = resources::worker_threads(&settings) {
        builder.worker_threads(n);
    }
    let runtime = builder.build()?;
    resources::start();
    let rt = runtime.handle().clone();
    let mut seeded = shares::saved_torrents();
    seeded.extend(shop::saved_torrents(&shop::dir()));
    let engine = torrent::Engine::start(rt.clone(), &settings, seeded)
        .map_err(|e| std::io::Error::other(format!("{e:#}")))?;

    startup::step("import et partages");
    let data = paths::data_dir();
    let catalogue = Arc::new(Mutex::new(catalogue));
    // Doublons arrivés avant les versions qui les écartent : retirés par
    // petits lots, le catalogue reste disponible entre deux.
    {
        let catalogue = catalogue.clone();
        let _ = std::thread::Builder::new()
            .name("menage-catalogue".into())
            .spawn(move || {
                let plan = match catalogue.lock().map(|c| c.tidy_plan()) {
                    Ok(Ok(plan)) => plan,
                    Ok(Err(e)) => {
                        eprintln!("ménage du catalogue : {e}");
                        return;
                    }
                    Err(_) => return,
                };
                let mut total = 0;
                crate::catalogue::steps::menage_debut(plan.len());
                for batch in plan.chunks(crate::catalogue::TIDY_BATCH) {
                    match catalogue.lock().map(|c| c.tidy_batch(batch)) {
                        Ok(Ok(n)) => {
                            total += n;
                            crate::catalogue::steps::cleanup_progress(batch.len());
                        }
                        Ok(Err(e)) => {
                            eprintln!("ménage du catalogue : {e}");
                            break;
                        }
                        Err(_) => break,
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                crate::catalogue::steps::menage_fin();
                if total > 0 {
                    eprintln!("ménage du catalogue : {total} copies Archive.org retirées");
                }
                if let Ok(Err(e)) = catalogue.lock().map(|c| c.tidy_once()) {
                    eprintln!("ménage du catalogue : {e}");
                }
            });
    }
    let wake_enrich = Arc::new(tokio::sync::Notify::new());
    let wake_meta = Arc::new(tokio::sync::Notify::new());
    let importer = import::Importer::new(
        rt.clone(),
        catalogue.clone(),
        load_or_create(&data.join("import-key"))?,
        load_or_create(&data.join("share-key"))?,
        wake_enrich.clone(),
    );
    let shares = shares::Shares::new(
        rt.clone(),
        engine.clone(),
        catalogue.clone(),
        load_or_create(&data.join("share-key"))?,
        wake_enrich.clone(),
    );
    enrich::start(
        &rt,
        catalogue.clone(),
        shares.clone(),
        load_or_create(&data.join("share-key"))?,
        wake_enrich.clone(),
    );
    meta::start(
        &rt,
        catalogue.clone(),
        load_or_create(&data.join("share-key"))?,
        wake_meta.clone(),
    );
    startup::step("partages");
    shares.sync(&settings.shares);
    startup::step("republication des imports");
    let moved = importer.republish(&settings.active_sources());
    if moved > 0 {
        eprintln!("{moved} fiches d'import publiées sous la clé de partage");
    }
    startup::step("sources");
    importer.start_if_due(&settings.active_sources());
    importer.count_folders(&settings.active_sources());

    startup::step("propositions et messagerie");
    let network = settings.network.clone();
    let settings = Arc::new(RwLock::new(settings));
    let found = peers::PeerList::default();
    let found_for_api = found.clone();
    let proposals = Arc::new(proposals::Proposals::new(load_or_create(
        &data.join("share-key"),
    )?));
    let messaging =
        messaging::Messaging::open(&data.join("node-key"), &data.join("messages.sqlite3"))?;
    let shop = shop::Shop::new(
        shop::dir(),
        load_or_create(&data.join("share-key"))?,
        found.clone(),
        settings.clone(),
        Some(engine.clone()),
        rt.clone(),
    );
    startup::step("mises à jour et boutique");
    let updater = update::Updater::new();
    update::start(&rt, updater.clone(), found.clone());
    let creator_mail = creator_mail::CreatorMail::open(&data.join("createur.sqlite3"))
        .map_err(std::io::Error::other)?;
    creator_mail::start(&rt, creator_mail.clone(), found.clone());
    startup::step("pairs");
    let relay_local = Arc::new(quic::relay::Local::default());
    // Porte d'entrée du port de fiches, relais et Iroh : sur leurs propres
    // fils. Sur ceux du moteur torrent, un travail lourd ou bloquant
    // affamait la boucle d'acceptation et figeait tout le port.
    let iroh_runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("veldra-iroh")
        .build()?;
    let irt = iroh_runtime.handle().clone();
    let internal = peers::start(
        network.listing_port,
        rt.clone(),
        catalogue.clone(),
        settings.clone(),
        found.clone(),
        proposals.clone(),
        messaging.clone(),
        updater.clone(),
        creator_mail.clone(),
        shop.clone(),
    );
    if let Some(internal) = internal {
        let relay = relay_local.clone();
        if let Err(e) = quic::front::start(
            &irt,
            network.listing_port,
            internal,
            Arc::new(move || relay.http()),
        ) {
            eprintln!("port de fiches {} indisponible : {e}", network.listing_port);
        }
    }
    // Messagerie sur ses propres fils : le moteur torrent, quand il attend
    // le disque, ne retarde plus l'envoi d'un message.
    let messaging_runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .thread_name("veldra-messages")
        .build()?;
    messaging::start(
        messaging_runtime.handle(),
        messaging.clone(),
        found.clone(),
        network.listing_port,
    );
    refresh_sources(importer.clone(), settings.clone());
    checkpoint_catalogue(catalogue.clone());
    lan::start(found.clone(), network.listing_port);
    startup::step("DHT");
    let found_for_quic = found.clone();
    let (status, dht) = node::start(
        found,
        network.dht_port,
        network.listing_port,
        network.rendezvous_key.clone(),
    )?;
    if let Some(internal) = internal {
        quic::start(
            &irt,
            quic::Start {
                data_dir: data.clone(),
                listing_port: network.listing_port,
                internal,
                peers: found_for_quic,
                status: status.clone(),
                dht: dht.clone(),
                relay: relay_local,
                rendezvous_key: network.rendezvous_key.clone(),
            },
        );
    }
    importer.set_dht(dht.clone());
    health::start(
        &rt,
        catalogue.clone(),
        settings.clone(),
        found_for_api.clone(),
        dht.clone(),
    );
    sharers::start(&rt, engine.clone(), settings.clone(), found_for_api.clone());
    let pseudos = pseudos::Pseudos::start(dht.clone(), data.join("pseudos.json"));
    wants::start(
        dht,
        engine.clone(),
        shares.clone(),
        status.clone(),
        network.listing_port,
    );
    startup::step("ports");
    portmap::start(settings.clone(), status.clone());
    vpn::natpmp::start(settings.clone());
    torrent::supervisor::start(engine.clone(), settings.clone());
    if !relay::active() {
        server::alerts::start();
    }
    {
        let counted = catalogue_path.clone();
        let flushed = catalogue.clone();
        disk_sleep::start(disk_sleep::Hooks {
            count: Box::new(move || relay::count_listings(&counted).0),
            flush: Box::new(move || {
                if let Ok(c) = flushed.lock() {
                    if let Err(e) = c.checkpoint() {
                        eprintln!("veille des disques : journal du catalogue : {e}");
                    }
                }
            }),
            engine: engine.clone(),
        });
    }
    torrent::planning::start(engine.clone(), settings.clone());
    torrent::executables::start(engine.clone(), readers.clone(), settings.clone());

    let home = home::Home::start(
        &data,
        load_or_create(&data.join("share-key"))?,
        engine.clone(),
        readers.clone(),
        shares.clone(),
        settings.clone(),
        rt.clone(),
    );

    let torznab = torznab::Torznab::start(
        &data,
        torznab::Context {
            readers: readers.clone(),
            catalogue: catalogue.clone(),
            settings: settings.clone(),
            peers: found_for_api.clone(),
        },
    );

    let services = api::Services {
        status,
        catalogue,
        readers,
        engine,
        settings,
        importer,
        shares,
        wake_enrich,
        wake_meta,
        pseudos,
        proposals,
        messaging,
        updater,
        creator_mail,
        calendar: calendar::Calendar::new(),
        maker: torrent_maker::Maker::default(),
        peers: found_for_api,
        shop,
        home,
        torznab,
        review_key: Arc::new(load_or_create(&data.join("share-key"))?),
        rt: rt.clone(),
    };
    startup::done();
    // Index des listes du catalogue : plusieurs minutes sur une grosse base,
    // donc en arrière-plan, service déjà ouvert.
    catalogue::build_indexes_in_background(&catalogue_path);
    api.ready(services);
    drop(iroh_runtime);
    drop(messaging_runtime);
    drop(runtime);
    Ok(())
}

/// Vide régulièrement le journal WAL du catalogue (voir
/// `Catalogue::checkpoint`). Une première fois peu après le démarrage.
fn checkpoint_catalogue(catalogue: Arc<Mutex<Catalogue>>) {
    let _ = std::thread::Builder::new()
        .name("catalogue-wal".into())
        .spawn(move || {
            disk_sleep::pause_blocking(Duration::from_secs(90));
            loop {
                if let Ok(cat) = catalogue.lock() {
                    match cat.checkpoint() {
                        Ok((0, _, _)) => {}
                        Ok(_) => eprintln!(
                            "journal du catalogue : lectures en cours, nouvel essai plus tard"
                        ),
                        Err(e) => eprintln!("journal du catalogue : {e}"),
                    }
                }
                disk_sleep::pause_blocking(CHECKPOINT_EVERY);
            }
        });
}
const CHECKPOINT_EVERY: Duration = Duration::from_secs(10 * 60);

/// Relit les sources quand la fréquence choisie (Réglages > Sources) est
/// écoulée, pour ajouter les nouveautés.
fn refresh_sources(importer: import::Importer, settings: Arc<RwLock<Settings>>) {
    let _ = std::thread::Builder::new()
        .name("sources".into())
        .spawn(move || loop {
            disk_sleep::pause_blocking(CHECK_SOURCES);
            if let Ok(s) = settings.read() {
                importer.start_if_due(&s.active_sources());
            }
        });
}

/// Arrête le service sans toucher au démarrage automatique. systemd est
/// prévenu d'abord, sinon il le relancerait aussitôt.
fn stop() -> std::io::Result<()> {
    autostart::stop();
    match local_api::request("POST", "/v1/arret", None) {
        Ok(_) | Err(local_api::ClientError::Unreachable) => Ok(()),
        Err(e) => Err(std::io::Error::other(e.to_string())),
    }
}

fn status() -> std::io::Result<()> {
    match local_api::fetch_status() {
        Ok(s) => {
            println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default());
            Ok(())
        }
        Err(_) => Err(std::io::Error::other("le service ne répond pas")),
    }
}
