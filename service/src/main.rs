//! veldrad: Veldra background service.
//!
//! It runs permanently, even when the window is closed: it keeps the
//! DHT node connected and answers the graphical client through the local API.
//!
//! Usage:
//!   veldrad run        starts the service (this is what the auto startup does)
//!   veldrad install    registers the service at PC startup and starts it
//!   veldrad uninstall  removes the automatic startup and stops the service
//!   veldrad stop       stops the running service (it will start again at the next
//!                      PC startup)
//!   veldrad status     shows the state of the running service
//!   veldrad build-id   shows the number of this version
//!   veldrad cle-createur  creates a creator key (to be done only once)
//!   veldrad relais-…   driving a relay on a server (see `relais`)
//!   veldrad jeton      direct-connection token of a Docker container
//!                      (see `direct`)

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

/// The catalogue sources are re-read every 6 hours.
/// How often we check whether a re-read of the sources is due.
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
            // After an update on Windows: the old service releases the port.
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
            eprintln!("veldrad: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> std::io::Result<()> {
    // The API port serves as a lock: if it is taken, a service is already running.
    let server = match api::bind() {
        Ok(server) => server,
        Err(_) if local_api::fetch_status().is_ok() => {
            eprintln!("veldrad: a service is already running, nothing to do.");
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    startup::watchdog();
    let token = local_api::load_or_create_token()?;
    let api = api::serve_early(server, token);
    // Docker container: the application connects to it directly (without SSH).
    if relay::active() {
        direct::listen::start();
        web_page::start();
    }
    let settings = Settings::load();
    disk_sleep::configure(&settings.disk_sleep);
    vpn::init(&settings.network.vpn_interface);
    startup::step("port opened by the VPN");
    vpn::natpmp::startup(&settings.network);

    startup::step("catalogue");
    let catalogue_path = paths::data_dir().join("catalogue.sqlite3");
    let catalogue = Catalogue::open(&catalogue_path).map_err(std::io::Error::other)?;
    let readers = catalogue::Readers::open(&catalogue_path).map_err(std::io::Error::other)?;
    // Searches and health reports requested by the other Veldra instances.
    peer_search::init(catalogue::Readers::open(&catalogue_path).map_err(std::io::Error::other)?);
    // Older versions added demo listings: we remove them.
    if let Err(e) = catalogue.remove_demo() {
        eprintln!("catalogue cleanup: {e}");
    }

    startup::step("torrent engine");
    let mut builder = tokio::runtime::Builder::new_multi_thread();
    builder.enable_all().thread_name("veldra-torrent");
    // Server in small NAS mode: fewer threads (Settings › Server).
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

    startup::step("import and shares");
    let data = paths::data_dir();
    let catalogue = Arc::new(Mutex::new(catalogue));
    // Duplicates that arrived before the versions that filter them out: removed in
    // small batches, the catalogue stays available between two.
    {
        let catalogue = catalogue.clone();
        let _ = std::thread::Builder::new()
            .name("menage-catalogue".into())
            .spawn(move || {
                let plan = match catalogue.lock().map(|c| c.tidy_plan()) {
                    Ok(Ok(plan)) => plan,
                    Ok(Err(e)) => {
                        eprintln!("catalogue cleanup: {e}");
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
                            eprintln!("catalogue cleanup: {e}");
                            break;
                        }
                        Err(_) => break,
                    }
                    std::thread::sleep(std::time::Duration::from_millis(500));
                }
                crate::catalogue::steps::menage_fin();
                if total > 0 {
                    eprintln!("catalogue cleanup: {total} Archive.org copies removed");
                }
                if let Ok(Err(e)) = catalogue.lock().map(|c| c.tidy_once()) {
                    eprintln!("catalogue cleanup: {e}");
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
    startup::step("shares");
    shares.sync(&settings.shares);
    startup::step("import republication");
    let moved = importer.republish(&settings.active_sources());
    if moved > 0 {
        eprintln!("{moved} import listings published under the share key");
    }
    startup::step("sources");
    importer.start_if_due(&settings.active_sources());
    importer.count_folders(&settings.active_sources());

    startup::step("proposals and messaging");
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
    startup::step("updates and shop");
    let updater = update::Updater::new();
    update::start(&rt, updater.clone(), found.clone());
    let creator_mail = creator_mail::CreatorMail::open(&data.join("createur.sqlite3"))
        .map_err(std::io::Error::other)?;
    creator_mail::start(&rt, creator_mail.clone(), found.clone());
    startup::step("peers");
    let relay_local = Arc::new(quic::relay::Local::default());
    // Entry point of the listings port, relay and Iroh: on their own
    // threads. On the torrent engine's, a heavy or blocking job
    // starved the accept loop and froze the whole port.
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
            eprintln!("listings port {} unavailable: {e}", network.listing_port);
        }
    }
    // Messaging on its own threads: the torrent engine, when it waits for
    // the disk, no longer delays sending a message.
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
                        eprintln!("disk sleep: catalogue log: {e}");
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
    // Catalogue list indexes: several minutes on a big database,
    // hence in the background, service already open.
    catalogue::build_indexes_in_background(&catalogue_path);
    api.ready(services);
    drop(iroh_runtime);
    drop(messaging_runtime);
    drop(runtime);
    Ok(())
}

/// Regularly empties the catalogue's WAL journal (see
/// `Catalogue::checkpoint`). Once shortly after startup.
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
                        Err(e) => eprintln!("catalogue log: {e}"),
                    }
                }
                disk_sleep::pause_blocking(CHECKPOINT_EVERY);
            }
        });
}
const CHECKPOINT_EVERY: Duration = Duration::from_secs(10 * 60);

/// Re-reads the sources when the chosen frequency (Settings > Sources) has
/// elapsed, to add the new items.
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

/// Stops the service without touching the automatic startup. systemd is
/// notified first, otherwise it would restart it right away.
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
