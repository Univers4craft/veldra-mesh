//! Built-in torrent engine (librqbit): no external software is
//! needed to download. Downloads resume after a restart thanks to
//! session persistence.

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

/// Maximum peers per torrent (128 by default in the engine): with
/// several downloads, enough for throughput without saturating the router.
const PEERS_PER_TORRENT: usize = 60;

#[derive(Clone)]
pub struct Engine {
    session: Arc<Session>,
    rt: Handle,
    /// Magnet links whose metadata the engine is still looking for, by
    /// fingerprint. Adding one therefore never blocks the interface.
    pending: Arc<Mutex<BTreeMap<String, Pending>>>,
    /// Torrents of My shares: absent from the downloads list,
    /// so the originals cannot be deleted by mistake.
    shared: Arc<Mutex<HashSet<String>>>,
    /// Shared folders, opened read-only (see `readonly`).
    folders: readonly::ShareFolders,
    /// Tracking and holds of the supervisor (see `supervisor`).
    watch: Arc<Mutex<Watch>>,
    /// False if the torrent port is taken: we download, but nobody
    /// can connect to us.
    listening: bool,
    torrents_dir: PathBuf,
    /// .torrent files generated from a listing (see `export`).
    exports: Arc<Mutex<export::Exports>>,
    /// Executables spotted in the downloads (see `executables`).
    exe_guard: Arc<Mutex<executables::Guard>>,
    /// Chosen sharing durations (see `duration`).
    seed_times: Arc<Mutex<duration::SeedTimes>>,
}

struct Pending {
    name: String,
    error: Option<String>,
    since: Instant,
    /// Settings of the add in progress, to restart the metadata search
    /// with a sharer that was found (see `mutual_aid`). Absent:
    /// nothing to restart.
    relaunch: Option<mutual_aid::Relaunch>,
}

/// Torrent created for a shared folder.
pub struct Seeded {
    pub info_hash: String,
    pub magnet: String,
    pub total_bytes: u64,
}

impl Engine {
    /// `shares`: torrents of the already registered shares (fingerprint, folder).
    pub fn start(
        rt: Handle,
        settings: &Settings,
        shares: Vec<(String, PathBuf)>,
    ) -> anyhow::Result<Self> {
        Self::start_in(rt, settings, shares, paths::data_dir().join("torrents"))
    }

    /// Like `start`, with the engine state stored in `torrents_dir`.
    pub fn start_in(
        rt: Handle,
        settings: &Settings,
        shares: Vec<(String, PathBuf)>,
        torrents_dir: PathBuf,
    ) -> anyhow::Result<Self> {
        // Detailed steps: a frozen startup says where it stopped.
        crate::startup::step("torrent engine: resuming after stop");
        disk::raise_open_files_limit();
        let dir = settings.download_dir.clone();
        let prepared = recovery::prepare(&torrents_dir);
        // Share whose file has disappeared: its torrent must not stay
        // orphaned in the session (it would recreate the file, see there).
        recovery::forget_unreadable_shares(&torrents_dir, &shares);
        // Downloads set aside are searched afterwards: we keep
        // their leftovers.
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
        // Listening for incoming peers, needed to share; if the port
        // is taken, we start anyway (download only).
        let listen_ip = crate::vpn::bind_ip()
            .filter(|_| !crate::vpn::is_cut())
            .unwrap_or(Ipv4Addr::UNSPECIFIED);
        // Port opened by the VPN (NAT-PMP) if there is one, otherwise the one from the settings.
        let port = crate::vpn::natpmp::torrent_port(&settings.network);
        let listen = ListenerOptions {
            listen_addr: (listen_ip, port).into(),
            // Opening on the router is handled by `portmap`, according to the settings.
            enable_upnp_port_forwarding: false,
            ipv4_only: true,
            ..Default::default()
        };
        crate::startup::step("torrent engine: opening the session");
        let session = match rt.block_on(Session::new_with_opts(
            dir.clone(),
            options(settings, Some(listen), &folders, &torrents_dir),
        )) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot listen for peers ({e:#}), sharing limited");
                match rt.block_on(Session::new_with_opts(
                    dir.clone(),
                    options(settings, None, &folders, &torrents_dir),
                )) {
                    Ok(s) => s,
                    // The engine cannot bind to the VPN adapter: nothing
                    // goes out, rather than going through the normal connection.
                    Err(e) if vpn_device().is_some() => {
                        eprintln!("VPN: torrent engine not bound to the adapter ({e:#}), traffic cut");
                        rt.block_on(Session::new_with_opts(
                            dir.clone(),
                            options_cut(settings, &folders, torrents_dir.clone()),
                        ))?
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        crate::startup::step("torrent engine: downloads recovered");
        let recovered = rt.block_on(recovery::finish(
            &session,
            &torrents_dir,
            &prepared,
            &dir,
            &keep,
        ));
        if recovered > 0 {
            eprintln!("{recovered} download(s) recovered after a hard stop");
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

    /// Applies the speed limits currently in force (schedule included), without
    /// touching the torrents. Does nothing if they have not changed.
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

    /// Sharing duration chosen for a download (`None`: no end).
    pub fn set_seed_time(&self, id: &str, limit: Option<duration::Limit>) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        let restart = self.seed_times().set(id, limit, now_unix());
        if restart {
            self.rt.block_on(self.session.unpause(&h))?;
        }
        Ok(())
    }

    /// Supervisor sweep: notes the end of downloads and pauses
    /// those whose sharing duration has elapsed.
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
                eprintln!("cannot end sharing: {e:#}");
            }
        }
    }

    fn watch(&self) -> MutexGuard<'_, Watch> {
        self.watch.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Downloads (excluding shares) in the order they were added.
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

    /// Raw engine, for the tests of other modules.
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

    /// Downloads waiting: nobody is connected to send them.
    pub fn waiting(&self) -> Vec<String> {
        self.list()
            .into_iter()
            .filter(|t| {
                matches!(t.state, "actif" | "metadonnees") && t.peers == 0 && t.error.is_none()
            })
            .map(|t| t.id)
            .collect()
    }

    /// Cumulative rates, in bytes per second.
    pub fn totals(&self) -> (u64, u64) {
        self.all_rates()
    }

    /// Rates of all torrents, shares included.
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

    /// Pause requested by the user: the supervisor no longer touches it.
    pub fn pause(&self, id: &str) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        let held = {
            let mut w = self.watch();
            w.forced.remove(id);
            w.stop_web(id);
            w.release(id).is_some()
        };
        match self.rt.block_on(self.session.pause(&h)) {
            // Already stopped by the supervisor: it simply stays paused.
            Err(_) if held => Ok(()),
            other => other,
        }
    }

    /// Resume requested by the user. A download that was waiting for its
    /// turn goes ahead of the queue; one that is waiting for space stays
    /// on hold as long as it is missing.
    pub fn resume(&self, id: &str) -> anyhow::Result<()> {
        let h = self.handle(id)?;
        // "Reshare" after a sharing duration has elapsed.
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

    /// Disk sleep: pauses all running torrents,
    /// shares included, and returns their fingerprints to restart them afterwards.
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

    /// Restarts the torrents paused by `disk_sleep_pause`.
    pub(crate) fn disk_sleep_resume(&self, hashes: &[String]) {
        for hash in hashes {
            let Some(h) = parse_hash(hash)
                .ok()
                .and_then(|id| self.session.get(TorrentIdOrHash::Hash(id)))
            else {
                continue;
            };
            if let Err(e) = self.rt.block_on(self.session.unpause(&h)) {
                eprintln!("disk sleep: cannot resume sharing: {e:#}");
            }
        }
    }

    /// Pause by the supervisor (queue, disk space).
    pub(crate) fn hold(&self, h: &Arc<ManagedTorrent>) {
        if let Err(e) = self.rt.block_on(self.session.pause(h)) {
            eprintln!("cannot put on hold: {e:#}");
        }
    }

    /// Restart by the supervisor: end of wait or new attempt after
    /// an error (the engine then rechecks the files).
    pub(crate) fn restart(&self, h: &Arc<ManagedTorrent>) {
        if let Err(e) = self.rt.block_on(self.session.unpause(h)) {
            eprintln!("cannot restart: {e:#}");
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
            // Download set aside at startup: no longer to be searched.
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
        // VPN active: DHT, trackers, peer connections and download
        // of the .torrent files are bound to its adapter. If it goes down, nothing goes out through
        // the normal connection, even before monitoring notices.
        bind_device_name: vpn_device(),
        ..options_normal(settings, listen, folders, torrents_dir)
    }
}

/// VPN cut: no DHT, no trackers, no listening, and peer connections
/// go through a relay that does not exist. Nothing leaves this PC.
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

/// Adapter to which the torrent engine is bound (DHT, trackers, peers, LSD).
/// Linux: SO_BINDTODEVICE; macOS: IP_BOUND_IF; Windows: IP_UNICAST_IF
/// (patched copy of librqbit-dualstack-sockets in vendor/).
fn vpn_device() -> Option<String> {
    let device = crate::vpn::device();
    // On Windows, the librqbit web client (HTTP trackers) does not bind
    // to an adapter: we force the VPN's one on it, which starts from its address
    // (Windows only sends a packet through the adapter of its source address).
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
                // Disk sleep: the DHT table is only rewritten once per
                // interval between two sessions (60 s otherwise).
                dump_interval: (settings.disk_sleep.active && crate::relay::active()).then(|| {
                    std::time::Duration::from_secs(
                        u64::from(settings.disk_sleep.every_hours) * 3600,
                    )
                }),
            }),
            ..Default::default()
        }),
        fastresume: true,
        // Tests: without local discovery (LSD), an engine does not find on its own
        // the other engines of the test through the home network, which
        // skewed "without the given peer, nothing arrives" (mutual aid).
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

/// Smallest useful limit: the engine reserves rates in blocks of
/// 16 KiB; a lower limit would make every block fail.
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
