//! Updates: built and signed on GitHub, verified everywhere.
//!
//! - Each version is built by the "Paquets" workflow, then signed
//!   with a publication key that exists only in GitHub, after
//!   manual approval by the creator (see `veldra_core::release`). No PC,
//!   not even the creator's, publishes a version.
//! - By default, the service reads the GitHub Releases (see `github`) every
//!   10 minutes. If GitHub does not answer twice in a row, it is
//!   no longer queried for 24 h (the "Check for updates" button
//!   tries it anyway) and the service asks the other Veldra instances
//!   (`/v1/maj`, at most every 30 minutes): the version listing and the
//!   files are verified there in exactly the same way (signature,
//!   SHA-256 fingerprint, newer number).
//! - Each service keeps the latest signed listing it knows and serves its
//!   files to the others: the network keeps updating even if
//!   the GitHub repository disappears.
//! - A new version is downloaded and verified, then waits for
//!   the user to click "Install", unless they chose
//!   automatic installation (see `source`). A relay without a window
//!   installs itself.

mod apply;
pub mod github;
pub mod public;
pub mod source;
mod store;

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use veldra_core::keychain::Keychain;
use veldra_core::release::{self, Package, Release};

use crate::peers::PeerList;
use source::{Choice, Source};
use store::Store;

const FIRST_CHECK_AFTER: Duration = Duration::from_secs(120);
/// GitHub is queried every 10 minutes (a single request to the API).
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
/// The other Veldra instances, at most every 30 minutes (up to 50 peers
/// queried: we do not ask them at every round).
const PEERS_EVERY: u64 = 30 * 60;
/// GitHub unreachable: no more automatic attempts for 24 h.
const GITHUB_PAUSE: u64 = 24 * 3600;
const MAX_RELEASE_BYTES: usize = 256 * 1024;
/// Exit code that asks the automatic startup to restart the service.
const RESTART_CODE: i32 = 75;
/// Consecutive failures (GitHub unreachable) before the 24 h pause: a single
/// miss (Wi-Fi reconnecting, wake from sleep) is not enough.
const GITHUB_FAILURES_BEFORE_PAUSE: u32 = 2;

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub build: u64,
    pub commit: &'static str,
    pub platform: String,
    /// The software contains a publication key: updates work.
    pub enabled: bool,
    /// The creator's key is on this PC (letters, transition countersignature).
    pub creator: bool,
    /// This PC installs itself (false for a version built by hand).
    pub self_update: bool,
    /// Latest known version (GitHub or other Veldra instances), signature verified.
    pub latest: Option<Latest>,
    pub state: &'static str,
    pub message: String,
    pub checked_at: u64,
    /// Chosen source: "github", "pair" or "aucune".
    pub source: &'static str,
    /// Install without asking.
    pub auto: bool,
    /// Latest version found on GitHub.
    pub github: Option<Latest>,
    /// Version downloaded and verified, waiting for the "Install" click.
    pub pending: Option<Latest>,
    /// A search (or the download that follows it) is in progress.
    pub checking: bool,
    /// Number of searches finished since startup: the window thus knows
    /// that "its" search is finished.
    pub checks: u64,
    /// Where the answer of the last search came from: "github", "pair"
    /// or "" (nobody answered).
    pub via: &'static str,
    /// GitHub unreachable: no automatic attempt before this date
    /// (Unix seconds, 0 = no pause).
    pub github_pause_until: u64,
    /// This service is a server (Docker, NAS or Linux relay).
    #[serde(rename = "relais")]
    pub relay: bool,
    /// Current server version ("1.4.0"), empty before the first.
    #[serde(rename = "serveur_version")]
    pub server_version: &'static str,
    /// Latest published server version (GitHub), signature verified.
    #[serde(rename = "serveur")]
    pub server: Option<ServerLatest>,
    /// Published server versions, from most recent to oldest.
    #[serde(rename = "historique")]
    pub history: Vec<github::ServerEntry>,
    /// Server: a previous version is kept (rollback possible).
    pub precedent: bool,
    /// Server: discarded version (rollback requested, or version that
    /// did not start); it will not be reinstalled.
    #[serde(rename = "bloquee")]
    pub blocked: u64,
}

/// Latest server version.
#[derive(Clone, Serialize)]
pub struct ServerLatest {
    pub version: String,
    #[serde(flatten)]
    pub latest: Latest,
}

#[derive(Clone, Serialize)]
pub struct Latest {
    pub build: u64,
    pub commit: String,
    pub published_at: u64,
    pub notes: String,
    /// Countersigned by the old key: the earlier versions accept it.
    pub legacy: bool,
}

impl Latest {
    fn of(r: &Release) -> Self {
        Self {
            build: r.body.build,
            commit: r.body.commit.clone(),
            published_at: r.body.published_at,
            notes: r.body.notes.clone(),
            legacy: !r.signature.is_empty(),
        }
    }
}

/// Version ready: files downloaded and verified, not yet installed.
struct Ready {
    package: Package,
    dir: PathBuf,
    latest: Latest,
}

/// Where to download the files of a version from.
enum Origin<'a> {
    Github(&'a reqwest::Client, &'a github::Found),
    Peers(&'a reqwest::Client, &'a [std::net::SocketAddrV4]),
}

pub struct Updater {
    store: Store,
    status: Mutex<Status>,
    busy: tokio::sync::Mutex<()>,
    source_file: PathBuf,
    choice: Mutex<Choice>,
    github_failures: AtomicU32,
    /// File that keeps the end of the GitHub pause from one startup to the next.
    pause_file: PathBuf,
    /// Last query of the other Veldra instances (Unix seconds).
    peers_at: AtomicU64,
    ready: Mutex<Option<Ready>>,
    /// Version already announced on the Home page (a single notification per version).
    notified: AtomicU64,
    /// Server: discarded version, kept in `maj/bloquee`.
    blocked: AtomicU64,
    blocked_file: PathBuf,
}

impl Updater {
    pub fn new() -> Arc<Self> {
        if let Some(dir) = apply::install_dir() {
            apply::cleanup(&dir);
        }
        let updater = Self::in_dir(veldra_core::paths::data_dir().join("maj"));
        updater.refresh_creator();
        if crate::relay::active() {
            if let Some(dir) = apply::install_dir() {
                if let Some(build) = apply::take_refused(&dir) {
                    eprintln!(
                        "mise à jour : la version {build} ne démarrait pas, elle est écartée"
                    );
                    updater.block(build);
                }
                if let Ok(mut s) = updater.status.lock() {
                    s.precedent = apply::has_previous(&dir);
                }
            }
        }
        updater
    }

    /// Without keychain or cleanup of the install folder (tests).
    pub fn in_dir(dir: std::path::PathBuf) -> Arc<Self> {
        let source_file = source::file(&dir);
        let chosen = source::load(&source_file);
        let pause_file = dir.join("github-pause");
        let blocked_file = dir.join("bloquee");
        let blocked = std::fs::read_to_string(&blocked_file)
            .ok()
            .and_then(|t| t.trim().parse::<u64>().ok())
            .unwrap_or(0);
        let pause = std::fs::read_to_string(&pause_file)
            .ok()
            .and_then(|t| t.trim().parse::<u64>().ok())
            .filter(|&until| until > now())
            .unwrap_or(0);
        let store = Store::new(dir);
        let status = Status {
            build: release::current_build(),
            commit: release::COMMIT,
            platform: release::platform(),
            enabled: !release::release_keys().is_empty(),
            self_update: apply::install_dir().is_some(),
            latest: store.release().as_ref().map(Latest::of),
            state: if chosen.source == Source::Off {
                "desactivees"
            } else {
                "a_jour"
            },
            source: chosen.source.as_str(),
            auto: chosen.auto,
            github_pause_until: pause,
            relay: crate::relay::active(),
            server_version: release::SERVER_VERSION,
            blocked,
            ..Status::default()
        };
        Arc::new(Self {
            store,
            status: Mutex::new(status),
            busy: tokio::sync::Mutex::new(()),
            source_file,
            choice: Mutex::new(chosen),
            github_failures: AtomicU32::new(0),
            pause_file,
            peers_at: AtomicU64::new(0),
            ready: Mutex::new(None),
            notified: AtomicU64::new(0),
            blocked: AtomicU64::new(blocked),
            blocked_file,
        })
    }

    /// Server: discards a version (it will no longer be installed).
    fn block(&self, build: u64) {
        self.blocked.store(build, Ordering::Relaxed);
        if let Err(e) = std::fs::write(&self.blocked_file, build.to_string()) {
            eprintln!("update: discarded version not saved: {e}");
        }
        if let Ok(mut s) = self.status.lock() {
            s.blocked = build;
        }
    }

    /// A version that can be installed: newer than the running one,
    /// and not discarded.
    fn wanted(&self, build: u64) -> bool {
        build > release::current_build() && build != self.blocked.load(Ordering::Relaxed)
    }

    /// Server: "Revert to the previous version". The running version
    /// is discarded, the previous one takes its place, then the service restarts.
    pub fn rollback(&self) -> Result<(), String> {
        if !crate::relay::active() {
            return Err("Seul un serveur revient à sa version précédente.".into());
        }
        let dir = apply::install_dir().ok_or("Ce serveur ne s'installe pas tout seul.")?;
        let restored = apply::restore_previous(&dir).map_err(|e| e.to_string())?;
        if !restored {
            return Err("Aucune version précédente n'est gardée sur ce serveur.".into());
        }
        self.block(release::current_build());
        if let Ok(mut r) = self.ready.lock() {
            *r = None;
        }
        self.set("installee", "Retour à la version précédente, redémarrage…");
        eprintln!("update: back to the previous version, restarting");
        restart_soon(&dir);
        Ok(())
    }

    /// Server: installs a ready version when it is time (automatic
    /// installation, and night window if chosen). Called every
    /// 10 minutes.
    fn apply_if_due(&self) {
        if !crate::relay::active() || !self.server_may_install() {
            return;
        }
        let ready = self.ready.lock().ok().and_then(|mut r| r.take());
        if let Some(ready) = ready {
            if !self.wanted(ready.latest.build) {
                return;
            }
            if let Err(e) = self.apply(&ready) {
                self.set("erreur", e);
            }
        }
    }

    /// Server: automatic installation is allowed now.
    fn server_may_install(&self) -> bool {
        use chrono::Timelike;
        let prefs = veldra_core::settings::Settings::load().relay_update;
        prefs.auto && prefs.now_ok(chrono::Local::now().hour())
    }

    fn choice(&self) -> Choice {
        self.choice.lock().map(|c| *c).unwrap_or_default()
    }

    pub fn source(&self) -> Source {
        self.choice().source
    }

    /// Settings › Updates: source and automatic installation.
    pub fn set_choice(&self, source: Option<Source>, auto: Option<bool>) -> Result<(), String> {
        let mut chosen = self.choice();
        if let Some(s) = source {
            chosen.source = s;
        }
        if let Some(a) = auto {
            chosen.auto = a;
        }
        source::save(&self.source_file, chosen).map_err(|e| e.to_string())?;
        if let Ok(mut c) = self.choice.lock() {
            *c = chosen;
        }
        self.github_failures.store(0, Ordering::Relaxed);
        if source == Some(Source::Github) {
            // GitHub re-chosen by hand: we retry it right away.
            self.set_github_pause(0);
        }
        if let Ok(mut s) = self.status.lock() {
            s.source = chosen.source.as_str();
            s.auto = chosen.auto;
            if chosen.source != Source::Github {
                s.github = None;
            }
            if chosen.source == Source::Off {
                s.state = "desactivees";
                s.message.clear();
            } else if s.state == "desactivees" || s.state == "erreur" {
                s.state = "a_jour";
                s.message.clear();
            }
        }
        Ok(())
    }

    /// The GitHub repository has disappeared: we keep peer to peer (same signature
    /// required), and notify the user on the Home page.
    fn github_off(&self, reason: &str) {
        if self.source() != Source::Github {
            return;
        }
        if let Err(e) = self.set_choice(Some(Source::Peer), None) {
            eprintln!("update: return to peer to peer impossible: {e}");
        }
        eprintln!("update: GitHub disabled ({reason}), return to peer to peer");
        crate::home::notify::push("maj_github_off", &[], Some("reglages:s-maj"));
    }

    pub fn status(&self) -> Status {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn release(&self) -> Option<Release> {
        self.store.release()
    }

    pub(crate) fn file(&self, sha256: &str) -> Option<std::path::PathBuf> {
        self.store.file(sha256)
    }

    fn set(&self, state: &'static str, message: impl Into<String>) {
        if let Ok(mut s) = self.status.lock() {
            s.state = state;
            s.message = message.into();
        }
    }

    fn checked(&self) {
        if let Ok(mut s) = self.status.lock() {
            s.checked_at = now();
        }
    }

    fn github_paused(&self) -> bool {
        self.status().github_pause_until > now()
    }

    /// Starts (or lifts, with 0) the GitHub pause, kept on disk.
    fn set_github_pause(&self, until: u64) {
        let result = if until == 0 {
            match std::fs::remove_file(&self.pause_file) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                other => other,
            }
        } else {
            std::fs::write(&self.pause_file, until.to_string())
        };
        if let Err(e) = result {
            eprintln!("update: GitHub pause not saved: {e}");
        }
        if let Ok(mut s) = self.status.lock() {
            s.github_pause_until = until;
        }
    }

    /// Marks a search as started, so that the window shows it as soon as
    /// the click happens (even before the task starts).
    fn mark_checking(&self) {
        if let Ok(mut s) = self.status.lock() {
            s.checking = true;
        }
    }

    /// Re-reads whether the creator's key is on this PC. The keychain is not read
    /// from an async task (its library starts its own engine
    /// and would crash).
    fn refresh_creator(&self) {
        let creator = release::stored_creator(&Keychain).is_some();
        if let Ok(mut s) = self.status.lock() {
            s.creator = creator;
        }
    }

    /// Keeps a verified listing if it brings something: newer
    /// version, or same version but countersigned for the earlier versions
    /// (to pass it on to them).
    fn remember(&self, r: &Release) {
        let better = match self.store.release() {
            None => true,
            Some(cur) if r.body.build > cur.body.build => true,
            Some(cur) => r.body == cur.body && cur.signature.is_empty() && !r.signature.is_empty(),
        };
        if better && self.store.save_release(r).is_ok() {
            let keep: Vec<String> = r
                .body
                .packages
                .iter()
                .flat_map(|p| p.files.iter().map(|f| f.sha256.clone()))
                .collect();
            self.store.prune(&keep);
            if let Ok(mut s) = self.status.lock() {
                s.latest = Some(Latest::of(r));
            }
        }
    }

    /// The creator's key (letters "A word to the creator"): kept
    /// only if it is the right one. It does not allow publishing.
    pub fn set_creator(&self, secret: &str) -> Result<(), String> {
        release::store_creator(&Keychain, secret).map_err(|e| e.to_string())?;
        self.refresh_creator();
        Ok(())
    }

    pub fn forget_creator(&self) -> Result<(), String> {
        release::forget_creator(&Keychain).map_err(|e| e.to_string())?;
        self.refresh_creator();
        Ok(())
    }

    /// Transition, on the creator's PC and by hand: adds the signature of
    /// the old key to the latest version validated on GitHub, so that the
    /// earlier versions (which only know this key) accept it. Cannot
    /// sign anything other than a listing already signed by GitHub.
    pub fn countersign(&self) -> Result<(), String> {
        let creator =
            release::stored_creator(&Keychain).ok_or("La clé du créateur n'est pas sur ce PC.")?;
        let mut r = self
            .store
            .release()
            .ok_or("Aucune version signée par GitHub n'est encore connue de ce PC.")?;
        r.countersign_legacy(&creator).map_err(|e| e.to_string())?;
        self.store.save_release(&r).map_err(|e| e.to_string())?;
        if let Ok(mut s) = self.status.lock() {
            s.latest = Some(Latest::of(&r));
        }
        eprintln!(
            "mise à jour : version {} contre-signée pour les anciennes versions",
            r.body.commit
        );
        Ok(())
    }

    /// Looks for a new version at the chosen source. GitHub first (except
    /// during its 24 h pause, which a manually requested search ignores);
    /// if it does not answer, the other Veldra instances.
    async fn check(&self, peers: &PeerList, manual: bool) {
        let Ok(_busy) = self.busy.try_lock() else {
            // A search or a download is already in progress: it is the one
            // that will set `checking` back to false when it finishes.
            return;
        };
        if let Ok(mut s) = self.status.lock() {
            s.checking = true;
            // The error of a previous search no longer holds: this one
            // will set it again if the problem is still there.
            if s.state == "erreur" {
                s.state = "a_jour";
                s.message.clear();
            }
        }
        let via = match self.source() {
            Source::Github => {
                if (manual || !self.github_paused()) && self.check_github().await {
                    "github"
                } else if self.peers_due(manual) {
                    self.check_peers(peers).await
                } else {
                    ""
                }
            }
            Source::Peer if self.peers_due(manual) => self.check_peers(peers).await,
            Source::Peer => "",
            Source::Off => {
                self.set("desactivees", "");
                self.checked();
                ""
            }
        };
        if let Ok(mut s) = self.status.lock() {
            s.checking = false;
            s.checks += 1;
            if !via.is_empty() || manual {
                s.via = via;
            }
        }
    }

    /// The other Veldra instances: at each manual search, otherwise at most every
    /// 30 minutes.
    fn peers_due(&self, manual: bool) -> bool {
        let now = now();
        let last = self.peers_at.load(Ordering::Relaxed);
        if manual || now.saturating_sub(last) >= PEERS_EVERY {
            self.peers_at.store(now, Ordering::Relaxed);
            true
        } else {
            false
        }
    }

    /// Asks GitHub for the latest Release. True if GitHub gave a
    /// signed version; false otherwise (the other Veldra instances then take over).
    async fn check_github(&self) -> bool {
        let client = match github::client() {
            Ok(c) => c,
            Err(e) => {
                self.set("erreur", e);
                return false;
            }
        };
        let platform = release::platform();
        let server = if crate::relay::active() {
            self.check_server(&client, &platform).await
        } else {
            None
        };
        let found = github::latest(&client, &platform).await;
        self.checked();
        let found = match found {
            Ok(found) => {
                self.github_failures.store(0, Ordering::Relaxed);
                if self.status().github_pause_until != 0 {
                    self.set_github_pause(0);
                }
                found
            }
            Err(github::Failure::RepoGone) => {
                self.github_off("dépôt introuvable");
                return false;
            }
            Err(github::Failure::Unreachable(e)) => {
                let n = self.github_failures.fetch_add(1, Ordering::Relaxed) + 1;
                if n >= GITHUB_FAILURES_BEFORE_PAUSE {
                    self.github_failures.store(0, Ordering::Relaxed);
                    self.set_github_pause(now() + GITHUB_PAUSE);
                    eprintln!("update: GitHub unreachable ({e}), 24 h pause");
                }
                self.set("erreur", format!("GitHub ne répond pas ({e})."));
                return false;
            }
            Err(github::Failure::Other(e)) => {
                self.set("erreur", e);
                return false;
            }
        };
        let Some(found) = found else {
            // The repository answers, but without a readable signed version for this
            // system: the other Veldra instances are queried too, just in case.
            if let Ok(mut s) = self.status.lock() {
                s.github = None;
                if s.state == "erreur" {
                    s.state = "a_jour";
                    s.message.clear();
                }
            }
            // Server: a server-only version may still come.
            if let Some((_, found)) = server.as_ref() {
                self.prepare_found(&client, found, &platform).await;
                return true;
            }
            return false;
        };
        self.remember(&found.release);
        if let Ok(mut s) = self.status.lock() {
            s.github = Some(Latest::of(&found.release));
            if s.state == "erreur" {
                s.state = "a_jour";
                s.message.clear();
            }
        }
        // Server: the most recent of the two, application version or
        // server-only version (published without touching the application).
        let best = match server.as_ref() {
            Some((_, s)) if s.release.body.build > found.release.body.build => s,
            _ => &found,
        };
        self.prepare_found(&client, best, &platform).await;
        true
    }

    /// Prepares a version found on GitHub if it is to be taken.
    async fn prepare_found(&self, client: &reqwest::Client, found: &github::Found, platform: &str) {
        if !self.wanted(found.release.body.build) {
            return;
        }
        let Some(package) = found.release.package(platform).cloned() else {
            return;
        };
        if let Err(e) = self.check_window_binary(&package) {
            self.set("erreur", e);
            return;
        }
        let latest = Latest::of(&found.release);
        if let Err(e) = self
            .prepare(package, latest, Origin::Github(client, found))
            .await
        {
            self.set("erreur", e);
        }
    }

    /// A PC with a window never takes a package without the window (server-only
    /// version arrived by mistake): service and window must
    /// stay on the same version.
    fn check_window_binary(&self, package: &Package) -> Result<(), String> {
        if crate::relay::active() {
            return Ok(());
        }
        let window = format!("veldra{}", std::env::consts::EXE_SUFFIX);
        let has_window = apply::install_dir().is_some_and(|d| d.join(&window).exists());
        if has_window && !package.files.iter().any(|f| f.name == window) {
            return Err("Version réservée aux serveurs : ignorée sur ce PC.".into());
        }
        Ok(())
    }

    /// Server: latest server-only version published on GitHub, and
    /// the version history for the window. An error here does not prevent
    /// the usual search.
    async fn check_server(
        &self,
        client: &reqwest::Client,
        platform: &str,
    ) -> Option<(String, github::Found)> {
        if let Ok(list) = github::server_history(client).await {
            if let Ok(mut s) = self.status.lock() {
                s.history = list;
            }
        }
        match github::latest_server(client, platform).await {
            Ok(Some((version, found))) => {
                if let Ok(mut s) = self.status.lock() {
                    s.server = Some(ServerLatest {
                        version: version.clone(),
                        latest: Latest::of(&found.release),
                    });
                }
                Some((version, found))
            }
            Ok(None) => None,
            Err(e) => {
                eprintln!("server update: {e}");
                None
            }
        }
    }

    /// Asks the other Veldra instances for the latest version. Returns "pair" if at
    /// least one of them gave a signed listing, "" otherwise.
    async fn check_peers(&self, peers: &PeerList) -> &'static str {
        // Peers reached through a tunnel have a loopback address
        // (127.0.0.1:port): they are not filtered here.
        let list: Vec<_> = peers.read().map(|p| p.clone()).unwrap_or_default();
        let client = match crate::vpn::client()
            .timeout(Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(_) => return "",
        };
        let mut best = self.store.release();
        let mut answered = false;
        let mut holders = Vec::new();
        for peer in list.iter().take(50) {
            let Ok(r) = fetch_release(&client, &format!("http://{peer}/v1/maj")).await else {
                continue;
            };
            if r.verify().is_err() {
                continue;
            }
            answered = true;
            match &best {
                Some(b) if r.body.build < b.body.build => continue,
                Some(b) if r.body == b.body => {
                    holders.push(*peer);
                    if b.signature.is_empty() && !r.signature.is_empty() {
                        best = Some(r);
                    }
                }
                _ => {
                    holders = vec![*peer];
                    best = Some(r);
                }
            }
        }
        self.checked();
        let via = if answered { "pair" } else { "" };
        let Some(best) = best else { return via };
        self.remember(&best);
        if !self.wanted(best.body.build) {
            return via;
        }
        let Some(package) = best.package(&release::platform()).cloned() else {
            return via; // No version yet for this system.
        };
        if let Err(e) =
            github::check_package(&package).and_then(|()| self.check_window_binary(&package))
        {
            self.set("erreur", e);
            return via;
        }
        if let Err(e) = self
            .prepare(package, Latest::of(&best), Origin::Peers(&client, &holders))
            .await
        {
            self.set("erreur", e);
        }
        via
    }

    /// Downloads and verifies the files of a newer version, then
    /// installs it (automatic installation, relay) or waits for the
    /// "Install" click.
    async fn prepare(
        &self,
        package: Package,
        latest: Latest,
        origin: Origin<'_>,
    ) -> Result<(), String> {
        let Some((dir, package)) = self.target(package) else {
            return Ok(());
        };
        let label = short(&latest.commit);
        let missing: Vec<_> = package
            .files
            .iter()
            .filter(|f| self.store.file(&f.sha256).is_none())
            .cloned()
            .collect();
        if !missing.is_empty() {
            self.set(
                "telechargement",
                format!("Téléchargement de la version {label}…"),
            );
        }
        for f in &missing {
            match origin {
                Origin::Github(client, found) => {
                    let url = found
                        .assets
                        .get(&github::asset_name(&release::platform(), &f.name))
                        .ok_or_else(|| format!("{} absent de la Release GitHub", f.name))?;
                    let bytes = github::download(client, url, f.size)
                        .await
                        .map_err(|e| format!("{} : {e}", f.name))?;
                    self.store
                        .receive(&f.sha256, f.size, bytes.as_slice())
                        .map_err(|e| format!("{} : {e}", f.name))?;
                }
                Origin::Peers(client, holders) => {
                    let mut ok = false;
                    for peer in holders {
                        let url = format!("http://{peer}/v1/maj/fichier/{}", f.sha256);
                        if let Ok(bytes) = fetch_file(client, &url, f.size).await {
                            if self
                                .store
                                .receive(&f.sha256, f.size, bytes.as_slice())
                                .is_ok()
                            {
                                ok = true;
                                break;
                            }
                        }
                    }
                    if !ok {
                        return Err(format!(
                            "{} : aucun pair ne l'a fourni, nouvel essai plus tard",
                            f.name
                        ));
                    }
                }
            }
        }
        let ready = Ready {
            package,
            dir,
            latest,
        };
        if crate::relay::active() {
            if self.server_may_install() {
                return self.apply(&ready);
            }
            let prefs = veldra_core::settings::Settings::load().relay_update;
            if let Ok(mut s) = self.status.lock() {
                s.pending = Some(ready.latest.clone());
                s.state = "prete";
                s.message = if prefs.auto {
                    format!("Version {label} prête : installée cette nuit, entre 3 h et 5 h.")
                } else {
                    format!("Version {label} prête : vérifiée, en attente de votre accord.")
                };
            }
            if let Ok(mut r) = self.ready.lock() {
                *r = Some(ready);
            }
            return Ok(());
        }
        if self.choice().auto {
            return self.apply(&ready);
        }
        let build = ready.latest.build;
        if let Ok(mut s) = self.status.lock() {
            s.pending = Some(ready.latest.clone());
            s.state = "prete";
            s.message = format!("Version {label} prête : vérifiée, en attente de votre accord.");
        }
        if let Ok(mut r) = self.ready.lock() {
            *r = Some(ready);
        }
        if self.notified.swap(build, Ordering::Relaxed) != build {
            crate::home::notify::push("maj_prete", &[("version", &label)], Some("reglages:s-maj"));
        }
        Ok(())
    }

    /// The user clicked "Install": the ready version replaces
    /// the running version, then the service restarts.
    pub fn install_ready(&self) -> Result<(), String> {
        let ready = self
            .ready
            .lock()
            .map_err(|_| "occupé")?
            .take()
            .ok_or("Aucune mise à jour n'attend d'être installée.")?;
        if ready.latest.build <= release::current_build() {
            return Err("Cette version est déjà installée.".into());
        }
        self.apply(&ready)
    }

    /// Folder to install into and files to replace, or `None` when this PC
    /// does not install itself.
    fn target(&self, mut package: Package) -> Option<(PathBuf, Package)> {
        let dir = apply::install_dir()?;
        // A relay only has the service: no window to install.
        if crate::relay::active() {
            package.files.retain(|f| f.name.starts_with("veldrad"));
        }
        Some((dir, package))
    }

    fn apply(&self, ready: &Ready) -> Result<(), String> {
        let label = short(&ready.latest.commit);
        if crate::relay::active() {
            apply::keep_previous(&ready.dir)
                .map_err(|e| format!("version précédente non gardée : {e}"))?;
        }
        apply::install(&self.store, &ready.package, &ready.dir)
            .map_err(|e| format!("installation impossible : {e}"))?;
        if let Ok(mut s) = self.status.lock() {
            s.pending = None;
            s.state = "installee";
            s.message = format!("Version {label} installée, redémarrage…");
        }
        eprintln!("update: version {label} installed, restarting");
        restart_soon(&ready.dir);
        Ok(())
    }
}

fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}

impl Updater {
    /// A file of the latest version for another system (the Linux
    /// service of a relay installed from Windows, for example), taken from
    /// the files of this PC or requested from the other Veldra instances, fingerprint verified.
    pub async fn package_file(
        &self,
        platform: &str,
        name: &str,
        peers: &PeerList,
    ) -> Result<std::path::PathBuf, String> {
        let release = self
            .store
            .release()
            .ok_or("Aucune version publiée n'est encore connue de ce PC.")?;
        let file = release
            .package(platform)
            .and_then(|p| p.files.iter().find(|f| f.name == name))
            .cloned()
            .ok_or_else(|| format!("La dernière version n'existe pas encore pour {platform}."))?;
        if let Some(path) = self.store.file(&file.sha256) {
            return Ok(path);
        }
        let client = crate::vpn::client()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|e| e.to_string())?;
        for peer in crate::peers::usable(peers).iter().take(50) {
            let url = format!("http://{peer}/v1/maj/fichier/{}", file.sha256);
            if let Ok(bytes) = fetch_file(&client, &url, file.size).await {
                if self
                    .store
                    .receive(&file.sha256, file.size, bytes.as_slice())
                    .is_ok()
                {
                    if let Some(path) = self.store.file(&file.sha256) {
                        return Ok(path);
                    }
                }
            }
        }
        Err("Aucun autre Veldra en ligne n'a fourni ce fichier : réessayez plus tard.".into())
    }
}

pub fn start(rt: &tokio::runtime::Handle, updater: Arc<Updater>, peers: PeerList) {
    rt.spawn(async move {
        tokio::time::sleep(FIRST_CHECK_AFTER).await;
        loop {
            if updater.status().enabled {
                updater.check(&peers, false).await;
                updater.apply_if_due();
            }
            crate::disk_sleep::pause(CHECK_EVERY).await;
        }
    });
}

/// Checks right away ("Check for updates" button, new
/// source chosen): GitHub is tried even during its pause. The window
/// then follows `checking` and `checks` in the state.
pub fn check_now(rt: &tokio::runtime::Handle, updater: Arc<Updater>, peers: PeerList) {
    if updater.status().enabled && updater.source() != Source::Off {
        updater.mark_checking();
    }
    rt.spawn(async move { updater.check(&peers, true).await });
}

fn now() -> u64 {
    crate::import::text::now()
}

async fn fetch_release(client: &reqwest::Client, url: &str) -> anyhow::Result<Release> {
    let bytes = fetch_file(client, url, MAX_RELEASE_BYTES as u64).await?;
    Ok(serde_json::from_slice(&bytes)?)
}

async fn fetch_file(client: &reqwest::Client, url: &str, max: u64) -> anyhow::Result<Vec<u8>> {
    let mut resp = client
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await?
        .error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() as u64 <= max, "réponse trop lourde");
    }
    Ok(raw)
}

/// Restarts the service in place (network setting changed, VPN cut or back).
pub(crate) fn restart_in_place() {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf))
    {
        restart_soon(&dir);
    }
}

/// Restarts the service on its new files. On Linux, systemd restarts
/// it by itself, and launchd on macOS; otherwise (Windows, or macOS
/// without automatic startup), a new `veldrad` waits for the old one
/// to release the port.
fn restart_soon(dir: &std::path::Path) {
    let exe = dir.join(format!("veldrad{}", std::env::consts::EXE_SUFFIX));
    // launchd gives its agents their label in XPC_SERVICE_NAME.
    let launchd = cfg!(target_os = "macos")
        && std::env::var("XPC_SERVICE_NAME").is_ok_and(|n| n == "org.veldra.veldrad");
    let respawn = cfg!(windows) || (cfg!(target_os = "macos") && !launchd);
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(2));
        if respawn {
            let _ = veldra_core::process::command(exe).arg("relance").spawn();
        }
        std::process::exit(RESTART_CODE);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_to_install_without_prepared_approval() {
        let u = Updater::in_dir(tempfile::tempdir().unwrap().keep());
        assert!(u.install_ready().is_err());
        let s = u.status();
        assert_eq!(s.source, "github");
        assert!(!s.auto);
        assert!(s.pending.is_none());
    }

    #[test]
    fn choice_kept() {
        let dir = tempfile::tempdir().unwrap().keep();
        let u = Updater::in_dir(dir.clone());
        u.set_choice(None, Some(true)).unwrap();
        u.set_choice(Some(Source::Peer), None).unwrap();
        let again = Updater::in_dir(dir);
        assert_eq!(
            again.choice(),
            Choice {
                source: Source::Peer,
                auto: true
            }
        );
    }

    #[test]
    fn github_pause_kept_then_lifted() {
        let dir = tempfile::tempdir().unwrap().keep();
        let u = Updater::in_dir(dir.clone());
        assert!(!u.github_paused());
        let until = now() + GITHUB_PAUSE;
        u.set_github_pause(until);
        assert!(u.github_paused());
        // Kept after a restart.
        let again = Updater::in_dir(dir.clone());
        assert_eq!(again.status().github_pause_until, until);
        // GitHub re-chosen by hand: the pause is lifted.
        again.set_choice(Some(Source::Github), None).unwrap();
        assert!(!again.github_paused());
        assert_eq!(Updater::in_dir(dir.clone()).status().github_pause_until, 0);
        // An already finished pause is ignored.
        std::fs::write(dir.join("github-pause"), "1").unwrap();
        assert_eq!(Updater::in_dir(dir).status().github_pause_until, 0);
    }

    #[test]
    fn peers_at_most_every_30_minutes() {
        let u = Updater::in_dir(tempfile::tempdir().unwrap().keep());
        assert!(u.peers_due(false));
        assert!(!u.peers_due(false));
        assert!(u.peers_due(true));
    }
}
