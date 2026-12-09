//! Moteur torrent intégré (librqbit) : aucun logiciel externe n'est
//! nécessaire pour télécharger. Les téléchargements reprennent après un
//! redémarrage grâce à la persistance de session.

use std::collections::{BTreeMap, HashSet};
use std::net::Ipv4Addr;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use librqbit::api::TorrentIdOrHash;
use librqbit::dht::Id20;
use librqbit::storage::StorageFactoryExt;
use librqbit::{
    ListenerOptions, ManagedTorrent, Session, SessionOptions, SessionPersistenceConfig,
};
use tokio::runtime::Handle;
use veldra_core::paths;
use veldra_core::settings::Settings;

pub mod detail;
pub mod diagnose;
pub mod disk;
pub mod duration;
#[cfg(test)]
mod endurance;
pub mod executables;
pub mod existing;
pub mod export;
pub mod files;
pub mod health;
pub mod info;
pub mod local;
mod magnet;
pub mod mutual_aid;
pub mod planning;
#[cfg(test)]
mod read_probe;
pub mod readonly;
pub mod recovery;
pub mod scrape;
mod seed;
pub mod supervisor;
pub mod trackers;
pub mod watch;
pub mod webseed;

pub use info::TorrentInfo;
use watch::{Hold, Watch};

/// Pairs au plus par torrent (128 par défaut dans le moteur) : avec
/// plusieurs téléchargements, assez pour le débit sans saturer la box.
const PEERS_PER_TORRENT: usize = 60;

#[derive(Clone)]
pub struct Engine {
    session: Arc<Session>,
    rt: Handle,
    /// Liens magnet dont le moteur cherche encore les métadonnées, par
    /// empreinte. L'ajout ne bloque donc jamais l'interface.
    pending: Arc<Mutex<BTreeMap<String, Pending>>>,
    /// Torrents de Mes partages : absents de la liste des téléchargements,
    /// pour qu'on ne puisse pas effacer les originaux par erreur.
    shared: Arc<Mutex<HashSet<String>>>,
    /// Dossiers des partages, ouverts en lecture seule (voir `readonly`).
    folders: readonly::ShareFolders,
    /// Suivi et mises en attente du superviseur (voir `supervisor`).
    watch: Arc<Mutex<Watch>>,
    /// Faux si le port des torrents est pris : on télécharge, mais personne
    /// ne peut se connecter à nous.
    listening: bool,
    torrents_dir: PathBuf,
    /// Fichiers .torrent générés depuis une fiche (voir `export`).
    exports: Arc<Mutex<export::Exports>>,
    /// Exécutables repérés dans les téléchargements (voir `executables`).
    exe_guard: Arc<Mutex<executables::Guard>>,
    /// Durées de partage choisies (voir `duree`).
    seed_times: Arc<Mutex<duration::SeedTimes>>,
}

struct Pending {
    name: String,
    error: Option<String>,
    since: Instant,
    /// Réglages de l'ajout en cours, pour relancer la recherche des
    /// métadonnées avec un partageur trouvé (voir `entraide`). Absent :
    /// rien à relancer.
    relaunch: Option<mutual_aid::Relaunch>,
}

/// Torrent créé pour un dossier partagé.
pub struct Seeded {
    pub info_hash: String,
    pub magnet: String,
    pub total_bytes: u64,
}

impl Engine {
    /// `shares` : torrents des partages déjà enregistrés (empreinte, dossier).
    pub fn start(
        rt: Handle,
        settings: &Settings,
        shares: Vec<(String, PathBuf)>,
    ) -> anyhow::Result<Self> {
        Self::start_in(rt, settings, shares, paths::data_dir().join("torrents"))
    }

    /// Comme `start`, avec l'état du moteur rangé dans `torrents_dir`.
    pub fn start_in(
        rt: Handle,
        settings: &Settings,
        shares: Vec<(String, PathBuf)>,
        torrents_dir: PathBuf,
    ) -> anyhow::Result<Self> {
        // Étapes détaillées : un démarrage figé dit où il s'est arrêté.
        crate::startup::step("moteur torrent : reprise après arrêt");
        disk::raise_open_files_limit();
        let dir = settings.download_dir.clone();
        let prepared = recovery::prepare(&torrents_dir);
        // Partage dont un fichier a disparu : son torrent ne doit pas rester
        // orphelin dans la session (il recréerait le fichier, voir là).
        recovery::forget_unreadable_shares(&torrents_dir, &shares);
        // Les téléchargements mis de côté sont recherchés après : on garde
        // leurs restes.
        let keep: HashSet<String> = shares
            .iter()
            .map(|(h, _)| h.clone())
            .chain(prepared.aside.iter().map(|a| a.hash.clone()))
            .collect();
        let folders = readonly::ShareFolders::default();
        {
            let mut map = folders.write().unwrap_or_else(|e| e.into_inner());
            for (hash, folder) in shares {
                if let Ok(id) = parse_hash(&hash) {
                    map.insert(id, folder);
                }
            }
        }
        // Écoute des pairs entrants, nécessaire pour partager ; si le port
        // est pris, on démarre quand même (téléchargement seul).
        let listen_ip = crate::vpn::bind_ip()
            .filter(|_| !crate::vpn::is_cut())
            .unwrap_or(Ipv4Addr::UNSPECIFIED);
        // Port ouvert par le VPN (NAT-PMP) s'il y en a un, sinon celui des réglages.
        let port = crate::vpn::natpmp::torrent_port(&settings.network);
        let listen = ListenerOptions {
            listen_addr: (listen_ip, port).into(),
            // L'ouverture par la box est gérée par `portmap`, selon les réglages.
            enable_upnp_port_forwarding: false,
            ipv4_only: true,
            ..Default::default()
        };
        crate::startup::step("moteur torrent : ouverture de la session");
        let session = match rt.block_on(Session::new_with_opts(
            dir.clone(),
            options(settings, Some(listen), &folders, &torrents_dir),
        )) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("écoute des pairs impossible ({e:#}), partage limité");
                match rt.block_on(Session::new_with_opts(
                    dir.clone(),
                    options(settings, None, &folders, &torrents_dir),
                )) {
                    Ok(s) => s,
                    // Le moteur ne peut pas se lier à la carte du VPN : rien
                    // ne sort, plutôt que de passer par la connexion normale.
                    Err(e) if vpn_device().is_some() => {
                        eprintln!("VPN : moteur torrent non lié à la carte ({e:#}), trafic coupé");
                        rt.block_on(Session::new_with_opts(
                            dir.clone(),
                            options_cut(settings, &folders, torrents_dir.clone()),
                        ))?
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        crate::startup::step("moteur torrent : téléchargements récupérés");
        let recovered = rt.block_on(recovery::finish(
            &session,
            &torrents_dir,
            &prepared,
            &dir,
            &keep,
        ));
        if recovered > 0 {
            eprintln!("{recovered} téléchargement(s) récupéré(s) après un arrêt brutal");
        }
        webseed::readd_leftovers(&session, &rt, &torrents_dir);
        let aside = prepared.aside;
        let engine = Self {
            listening: session.listen_addr().is_some(),
            session,
            rt,
            pending: Arc::default(),
            shared: Arc::default(),
            folders,
            watch: Arc::new(Mutex::new(Watch::load(watch::holds_file(&torrents_dir)))),
            exe_guard: Arc::new(Mutex::new(executables::Guard::load(
                executables::guard_file(&torrents_dir),
            ))),
            seed_times: Arc::new(Mutex::new(duration::SeedTimes::load(duration::file(
                &torrents_dir,
            )))),
            torrents_dir,
            exports: Arc::default(),
        };
        recovery::search_aside(&engine, aside);
        Ok(engine)
    }

    /// Applique les limites de vitesse en vigueur (planning compris), sans
    /// toucher aux torrents. Ne fait rien si elles n'ont pas changé.
    pub fn apply(&self, settings: &Settings) {
        let now = planning::limits_now(settings);
        let limits = &self.session.ratelimits;
        let down = limit(now.download_limit_kib);
        let up = limit(now.upload_limit_kib);
        if limits.get_download_bps() != down {
            limits.set_download_bps(down);
        }
        if limits.get_upload_bps() != up {
            limits.set_upload_bps(up);
        }
    }

    pub fn list(&self) -> Vec<TorrentInfo> {
        let now = Instant::now();
        let mut items = {
            let watch = self.watch();
            self.session.with_torrents(|it| {
                it.map(|(id, h)| (id, info::of(h, &watch, self.listening, now)))
                    .collect::<Vec<_>>()
            })
        };
        items.sort_by_key(|(id, _)| *id);
        let mut items: Vec<TorrentInfo> = items
            .into_iter()
            .map(|(_, t)| t)
            .filter(|t| !self.is_shared(&t.id))
            .collect();
        {
            let guard = self.exe_guard.lock().unwrap_or_else(|e| e.into_inner());
            for t in &mut items {
                t.executables = guard.alert(&t.id);
            }
        }
        {
            let seeds = self.seed_times();
            for t in &mut items {
                t.seed = seeds.info(&t.id);
                if t.seed.as_ref().is_some_and(|s| s.ended) {
                    t.state = "partage_fini";
                }
            }
        }
        for t in &mut items {
            t.mutual_aid = crate::sharers::state(&t.id);
        }
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        for (hash, p) in pending.iter() {
            if items.iter().any(|t| &t.id == hash) {
                continue;
            }
            let mut item = info::pending(
                hash,
                &p.name,
                p.error.as_deref(),
                now.duration_since(p.since),
            );
            item.mutual_aid = crate::sharers::state(hash);
            items.push(item);
        }
        items
    }

    fn seed_times(&self) -> MutexGuard<'_, duration::SeedTimes> {
        self.seed_times.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Durée de partage choisie pour un téléchargement (`None` : sans fin).
    pub fn set_seed_time(&self, id: &str, limit: Option<duration::Limit>) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        let restart = self.seed_times().set(id, limit, now_unix());
        if restart {
            self.rt.block_on(self.session.unpause(&h))?;
        }
        Ok(())
    }

    /// Relevé du superviseur : note la fin des téléchargements et met en
    /// pause ceux dont la durée de partage est écoulée.
    pub(crate) fn seed_tick(&self) {
        let finished: Vec<String> = self
            .downloads()
            .into_iter()
            .filter(|(_, h)| h.stats().finished)
            .map(|(hash, _)| hash)
            .collect();
        let stop = self.seed_times().tick(&finished, now_unix());
        for hash in stop {
            if let Err(e) = self.pause(&hash) {
                eprintln!("fin du partage impossible : {e:#}");
            }
        }
    }

    fn watch(&self) -> MutexGuard<'_, Watch> {
        self.watch.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Téléchargements (hors partages) dans l'ordre d'ajout.
    pub(crate) fn downloads(&self) -> Vec<(String, Arc<ManagedTorrent>)> {
        let mut all = self
            .session
            .with_torrents(|it| it.map(|(id, h)| (id, h.clone())).collect::<Vec<_>>());
        all.sort_by_key(|(id, _)| *id);
        all.into_iter()
            .map(|(_, h)| (h.info_hash().as_string(), h))
            .filter(|(hash, _)| !self.is_shared(hash))
            .collect()
    }

    /// Moteur brut, pour les essais d'autres modules.
    #[cfg(test)]
    pub(crate) fn session(&self) -> &Arc<Session> {
        &self.session
    }

    pub fn is_listening(&self) -> bool {
        self.listening
    }

    pub fn torrents_dir(&self) -> &Path {
        &self.torrents_dir
    }

    /// Téléchargements en attente : personne n'est connecté pour les envoyer.
    pub fn waiting(&self) -> Vec<String> {
        self.list()
            .into_iter()
            .filter(|t| {
                matches!(t.state, "actif" | "metadonnees") && t.peers == 0 && t.error.is_none()
            })
            .map(|t| t.id)
            .collect()
    }

    /// Débits cumulés, en octets par seconde.
    pub fn totals(&self) -> (u64, u64) {
        self.all_rates()
    }

    /// Débits de tous les torrents, partages compris.
    fn all_rates(&self) -> (u64, u64) {
        self.session.with_torrents(|it| {
            it.filter_map(|(_, h)| h.stats().live)
                .fold((0, 0), |(d, u), l| {
                    (
                        d + l.download_speed.as_bytes(),
                        u + l.upload_speed.as_bytes(),
                    )
                })
        })
    }

    /// Pause voulue par l'utilisateur : le superviseur n'y touche plus.
    pub fn pause(&self, id: &str) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        let held = {
            let mut w = self.watch();
            w.forced.remove(id);
            w.stop_web(id);
            w.release(id).is_some()
        };
        match self.rt.block_on(self.session.pause(&h)) {
            // Déjà arrêté par le superviseur : il reste simplement en pause.
            Err(_) if held => Ok(()),
            other => other,
        }
    }

    /// Reprise voulue par l'utilisateur. Un téléchargement qui attendait son
    /// tour passe devant la file ; un qui attend de la place reste en
    /// attente tant qu'elle manque.
    pub fn resume(&self, id: &str) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        // « Repartager » après une durée de partage écoulée.
        self.seed_times().reshare(id, now_unix());
        {
            let mut w = self.watch();
            anyhow::ensure!(
                w.holds.get(id) != Some(&Hold::Disk),
                "Pas assez de place sur le disque : libérez de l'espace ou changez de dossier \
                 de téléchargement. Il reprendra tout seul."
            );
            if w.release(id) == Some(Hold::File) {
                w.forced.insert(id.to_owned());
            }
            w.retries.remove(id);
        }
        self.rt.block_on(self.session.unpause(&h))
    }

    /// Veille des disques : met en pause tous les torrents qui tournent,
    /// partages compris, et rend leurs empreintes pour les relancer ensuite.
    pub(crate) fn disk_sleep_pause(&self) -> Vec<String> {
        let all = self
            .session
            .with_torrents(|it| it.map(|(_, h)| h.clone()).collect::<Vec<_>>());
        let mut paused = Vec::new();
        for h in all {
            let running = !matches!(
                h.stats().state,
                librqbit::TorrentStatsState::Paused
                    | librqbit::TorrentStatsState::Initializing { paused: true }
            );
            if running && self.rt.block_on(self.session.pause(&h)).is_ok() {
                paused.push(h.info_hash().as_string());
            }
        }
        paused
    }

    /// Relance les torrents mis en pause par `veille_pause`.
    pub(crate) fn disk_sleep_resume(&self, hashes: &[String]) {
        for hash in hashes {
            let Some(h) = parse_hash(hash)
                .ok()
                .and_then(|id| self.session.get(TorrentIdOrHash::Hash(id)))
            else {
                continue;
            };
            if let Err(e) = self.rt.block_on(self.session.unpause(&h)) {
                eprintln!("veille : reprise du partage impossible : {e:#}");
            }
        }
    }

    /// Mise en pause par le superviseur (file d'attente, place disque).
    pub(crate) fn hold(&self, h: &Arc<ManagedTorrent>) {
        if let Err(e) = self.rt.block_on(self.session.pause(h)) {
            eprintln!("mise en attente impossible : {e:#}");
        }
    }

    /// Relance par le superviseur : fin d'attente ou nouvel essai après
    /// une erreur (le moteur revérifie alors les fichiers).
    pub(crate) fn restart(&self, h: &Arc<ManagedTorrent>) {
        if let Err(e) = self.rt.block_on(self.session.unpause(h)) {
            eprintln!("relance impossible : {e:#}");
        }
    }

    pub(crate) fn watch_state(&self) -> Arc<Mutex<Watch>> {
        self.watch.clone()
    }

    pub(crate) fn exe_guard(&self) -> Arc<Mutex<executables::Guard>> {
        self.exe_guard.clone()
    }

    pub fn remove(&self, id: &str, delete_files: bool) -> anyhow::Result<()> {
        let removed = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(id)
            .is_some();
        anyhow::ensure!(
            !self.is_shared(id),
            "Ce torrent est un de vos partages : gérez-le dans Mes partages."
        );
        let hash = TorrentIdOrHash::Hash(parse_hash(id)?);
        if removed {
            // Téléchargement mis de côté au démarrage : plus à rechercher.
            recovery::forget_aside(&self.torrents_dir, id);
        }
        self.watch().forget(id);
        self.seed_times().forget(id);
        self.exe_guard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .forget(id);
        if self.session.get(hash).is_some() {
            return self.rt.block_on(self.session.delete(hash, delete_files));
        }
        if removed {
            Ok(())
        } else {
            anyhow::bail!("Téléchargement introuvable.")
        }
    }

    fn handle(&self, id: &str) -> anyhow::Result<Arc<ManagedTorrent>> {
        anyhow::ensure!(
            !self.is_shared(id),
            "Ce torrent est un de vos partages : gérez-le dans Mes partages."
        );
        self.session
            .get(TorrentIdOrHash::Hash(parse_hash(id)?))
            .ok_or_else(|| anyhow::anyhow!("Téléchargement introuvable."))
    }
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn options(
    settings: &Settings,
    listen: Option<ListenerOptions>,
    folders: &readonly::ShareFolders,
    torrents_dir: &Path,
) -> SessionOptions {
    let torrents_dir = torrents_dir.to_path_buf();
    if crate::vpn::is_cut() {
        return options_cut(settings, folders, torrents_dir);
    }
    SessionOptions {
        // VPN actif : DHT, trackers, connexions aux pairs et téléchargement
        // des .torrent sont liés à sa carte. Si elle tombe, rien ne sort par
        // la connexion normale, même avant que la surveillance le voie.
        bind_device_name: vpn_device(),
        ..options_normal(settings, listen, folders, torrents_dir)
    }
}

/// VPN coupé : ni DHT, ni trackers, ni écoute, et les connexions aux pairs
/// passent par un relais qui n'existe pas. Rien ne sort de ce PC.
fn options_cut(
    settings: &Settings,
    folders: &readonly::ShareFolders,
    torrents_dir: std::path::PathBuf,
) -> SessionOptions {
    SessionOptions {
        dht: None,
        disable_trackers: true,
        disable_local_service_discovery: true,
        listen: None,
        connect: Some(librqbit::ConnectionOptions {
            proxy_url: Some(format!("socks5://{}:9", crate::vpn::BLOCKED)),
            ..Default::default()
        }),
        ..options_normal(settings, None, folders, torrents_dir)
    }
}

/// Carte à laquelle lier le moteur torrent (DHT, trackers, pairs, LSD).
/// Linux : SO_BINDTODEVICE ; macOS : IP_BOUND_IF ; Windows : IP_UNICAST_IF
/// (copie corrigée de librqbit-dualstack-sockets dans vendor/).
fn vpn_device() -> Option<String> {
    let device = crate::vpn::device();
    // Sous Windows, le client web de librqbit (trackers HTTP) ne se lie pas
    // à une carte : on lui impose celui du VPN, qui part de son adresse
    // (Windows n'envoie un paquet que par la carte de son adresse source).
    #[cfg(windows)]
    librqbit_tracker_comms::set_http_client(
        device
            .as_ref()
            .and_then(|_| crate::vpn::client().build().ok()),
    );
    device
}

fn options_normal(
    settings: &Settings,
    listen: Option<ListenerOptions>,
    folders: &readonly::ShareFolders,
    torrents_dir: std::path::PathBuf,
) -> SessionOptions {
    SessionOptions {
        dht: Some(librqbit::DhtSessionConfig {
            persistence: Some(librqbit::dht::DhtPersistenceConfig {
                config_filename: Some(torrents_dir.join("dht.json")),
                // Veille des disques : la table du DHT n'est réécrite qu'une
                // fois par écart entre deux séances (60 s sinon).
                dump_interval: (settings.disk_sleep.active && crate::relay::active()).then(|| {
                    std::time::Duration::from_secs(
                        u64::from(settings.disk_sleep.every_hours) * 3600,
                    )
                }),
            }),
            ..Default::default()
        }),
        fastresume: true,
        // Tests : sans découverte locale (LSD), un moteur ne trouve pas tout
        // seul les autres moteurs du test par le réseau de la maison, ce qui
        // faussait « sans le pair donné, rien n'arrive » (entraide).
        disable_local_service_discovery: cfg!(test),
        default_storage_factory: Some(
            readonly::Factory {
                shares: folders.clone(),
            }
            .boxed(),
        ),
        ipv4_only: true,
        listen,
        persistence: Some(SessionPersistenceConfig::Json {
            folder: Some(torrents_dir),
        }),
        ratelimits: {
            let now = planning::limits_now(settings);
            librqbit::limits::LimitsConfig {
                download_bps: limit(now.download_limit_kib),
                upload_bps: limit(now.upload_limit_kib),
            }
        },
        client_name_and_version: Some(format!("Veldra {}", env!("CARGO_PKG_VERSION"))),
        peer_limit: Some(crate::resources::peers_per_torrent(
            settings,
            PEERS_PER_TORRENT,
        )),
        ..Default::default()
    }
}

/// Plus petite limite utile : le moteur réserve les débits par blocs de
/// 16 Kio ; une limite plus basse ferait échouer chaque bloc.
const MIN_LIMIT_KIB: u32 = 16;

fn limit(kib: u32) -> Option<NonZeroU32> {
    if kib == 0 {
        return None;
    }
    NonZeroU32::new(kib.max(MIN_LIMIT_KIB).saturating_mul(1024))
}

fn parse_hash(hex: &str) -> anyhow::Result<Id20> {
    hex.parse()
        .map_err(|_| anyhow::anyhow!("Identifiant invalide."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limit_never_below_one_block() {
        assert_eq!(limit(0), None);
        assert_eq!(limit(1).map(NonZeroU32::get), Some(16 * 1024));
        assert_eq!(limit(500).map(NonZeroU32::get), Some(500 * 1024));
    }
}
