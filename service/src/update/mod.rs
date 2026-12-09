//! Mises à jour : compilées et signées sur GitHub, vérifiées partout.
//!
//! - Chaque version est compilée par le workflow « Paquets », puis signée
//!   avec une clé de publication qui n'existe que dans GitHub, après
//!   validation manuelle du créateur (voir `veldra_core::release`). Aucun PC,
//!   pas même celui du créateur, ne publie de version.
//! - Par défaut, le service lit les Releases GitHub (voir `github`) toutes
//!   les 10 minutes. Si GitHub ne répond pas deux fois de suite, il n'est
//!   plus consulté pendant 24 h (le bouton « Rechercher une mise à jour »
//!   l'essaie quand même) et le service demande aux autres Veldra
//!   (`/v1/maj`, au plus toutes les 30 minutes) : la fiche de version et les
//!   fichiers y sont vérifiés exactement de la même façon (signature,
//!   empreinte SHA-256, numéro plus récent).
//! - Chaque service garde la dernière fiche signée qu'il connaît et sert ses
//!   fichiers aux autres : le réseau continue de se mettre à jour même si
//!   le dépôt GitHub disparaît.
//! - Une nouvelle version est téléchargée et vérifiée, puis attend que
//!   l'utilisateur clique sur « Installer », sauf s'il a choisi
//!   l'installation automatique (voir `source`). Un relais sans fenêtre
//!   s'installe seul.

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
/// GitHub est consulté toutes les 10 minutes (une seule requête à l'API).
const CHECK_EVERY: Duration = Duration::from_secs(10 * 60);
/// Les autres Veldra, au plus toutes les 30 minutes (jusqu'à 50 pairs
/// interrogés : on ne les sollicite pas à chaque tour).
const PEERS_EVERY: u64 = 30 * 60;
/// GitHub injoignable : plus aucun essai automatique pendant 24 h.
const GITHUB_PAUSE: u64 = 24 * 3600;
const MAX_RELEASE_BYTES: usize = 256 * 1024;
/// Code de sortie qui demande au démarrage automatique de relancer le service.
const RESTART_CODE: i32 = 75;
/// Échecs de suite (GitHub injoignable) avant la pause de 24 h : un seul
/// raté (Wi-Fi qui se reconnecte, sortie de veille) ne suffit pas.
const GITHUB_FAILURES_BEFORE_PAUSE: u32 = 2;

#[derive(Clone, Default, Serialize)]
pub struct Status {
    pub build: u64,
    pub commit: &'static str,
    pub platform: String,
    /// Le logiciel contient une clé de publication : les mises à jour marchent.
    pub enabled: bool,
    /// La clé du créateur est sur ce PC (lettres, contre-signature de transition).
    pub creator: bool,
    /// Ce PC s'installe tout seul (faux pour une version compilée à la main).
    pub self_update: bool,
    /// Dernière version connue (GitHub ou autres Veldra), signature vérifiée.
    pub latest: Option<Latest>,
    pub state: &'static str,
    pub message: String,
    pub checked_at: u64,
    /// Source choisie : « github », « pair » ou « aucune ».
    pub source: &'static str,
    /// Installer sans demander.
    pub auto: bool,
    /// Dernière version trouvée sur GitHub.
    pub github: Option<Latest>,
    /// Version téléchargée et vérifiée, qui attend le clic « Installer ».
    pub pending: Option<Latest>,
    /// Une recherche (ou le téléchargement qui la suit) est en cours.
    pub checking: bool,
    /// Nombre de recherches terminées depuis le démarrage : la fenêtre sait
    /// ainsi que « sa » recherche est finie.
    pub checks: u64,
    /// D'où vient la réponse de la dernière recherche : « github », « pair »
    /// ou « » (personne n'a répondu).
    pub via: &'static str,
    /// GitHub injoignable : pas d'essai automatique avant cette date
    /// (secondes Unix, 0 = pas de pause).
    pub github_pause_until: u64,
    /// Ce service est un serveur (relais Docker, NAS ou Linux).
    #[serde(rename = "relais")]
    pub relay: bool,
    /// Version du serveur en cours (« 1.4.0 »), vide avant la première.
    #[serde(rename = "serveur_version")]
    pub server_version: &'static str,
    /// Dernière version du serveur publiée (GitHub), signature vérifiée.
    #[serde(rename = "serveur")]
    pub server: Option<ServerLatest>,
    /// Versions du serveur publiées, de la plus récente à la plus ancienne.
    #[serde(rename = "historique")]
    pub history: Vec<github::ServerEntry>,
    /// Serveur : une version précédente est gardée (retour possible).
    pub precedent: bool,
    /// Serveur : version écartée (retour en arrière demandé, ou version qui
    /// ne démarrait pas) ; elle ne sera pas réinstallée.
    pub bloquee: u64,
}

/// Dernière version du serveur.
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
    /// Contre-signée par l'ancienne clé : les versions d'avant l'acceptent.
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

/// Version prête : fichiers téléchargés et vérifiés, pas encore installés.
struct Ready {
    package: Package,
    dir: PathBuf,
    latest: Latest,
}

/// D'où télécharger les fichiers d'une version.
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
    /// Fichier qui garde la fin de la pause GitHub d'un démarrage à l'autre.
    pause_file: PathBuf,
    /// Dernière consultation des autres Veldra (secondes Unix).
    peers_at: AtomicU64,
    ready: Mutex<Option<Ready>>,
    /// Version déjà annoncée sur l'Accueil (une seule notification par version).
    notified: AtomicU64,
    /// Serveur : version écartée, gardée dans `maj/bloquee`.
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

    /// Sans trousseau ni nettoyage du dossier d'installation (tests).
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
            state: if chosen.source == Source::Aucune {
                "desactivees"
            } else {
                "a_jour"
            },
            source: chosen.source.as_str(),
            auto: chosen.auto,
            github_pause_until: pause,
            relay: crate::relay::active(),
            server_version: release::SERVER_VERSION,
            bloquee: blocked,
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

    /// Serveur : écarte une version (elle ne sera plus installée).
    fn block(&self, build: u64) {
        self.blocked.store(build, Ordering::Relaxed);
        if let Err(e) = std::fs::write(&self.blocked_file, build.to_string()) {
            eprintln!("mise à jour : version écartée non enregistrée : {e}");
        }
        if let Ok(mut s) = self.status.lock() {
            s.bloquee = build;
        }
    }

    /// Une version qu'on peut installer : plus récente que celle en cours,
    /// et pas écartée.
    fn wanted(&self, build: u64) -> bool {
        build > release::current_build() && build != self.blocked.load(Ordering::Relaxed)
    }

    /// Serveur : « Revenir à la version précédente ». La version en cours
    /// est écartée, la précédente reprend sa place, puis le service redémarre.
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
        eprintln!("mise à jour : retour à la version précédente, redémarrage");
        restart_soon(&dir);
        Ok(())
    }

    /// Serveur : installe une version prête si c'est le moment (installation
    /// automatique, et fenêtre de nuit s'il l'a choisie). Appelé toutes les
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

    /// Serveur : l'installation automatique est permise maintenant.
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

    /// Réglages › Mises à jour : source et installation automatique.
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
            // GitHub rechoisi à la main : on le réessaie tout de suite.
            self.set_github_pause(0);
        }
        if let Ok(mut s) = self.status.lock() {
            s.source = chosen.source.as_str();
            s.auto = chosen.auto;
            if chosen.source != Source::Github {
                s.github = None;
            }
            if chosen.source == Source::Aucune {
                s.state = "desactivees";
                s.message.clear();
            } else if s.state == "desactivees" || s.state == "erreur" {
                s.state = "a_jour";
                s.message.clear();
            }
        }
        Ok(())
    }

    /// Le dépôt GitHub a disparu : on garde le pair à pair (même signature
    /// exigée), et on prévient l'utilisateur sur l'Accueil.
    fn github_off(&self, reason: &str) {
        if self.source() != Source::Github {
            return;
        }
        if let Err(e) = self.set_choice(Some(Source::Pair), None) {
            eprintln!("mise à jour : retour au pair à pair impossible : {e}");
        }
        eprintln!("mise à jour : GitHub désactivé ({reason}), retour au pair à pair");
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

    /// Commence (ou lève, avec 0) la pause GitHub, gardée sur le disque.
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
            eprintln!("mise à jour : pause GitHub non enregistrée : {e}");
        }
        if let Ok(mut s) = self.status.lock() {
            s.github_pause_until = until;
        }
    }

    /// Marque une recherche comme lancée, pour que la fenêtre l'affiche dès
    /// le clic (avant même que la tâche ne démarre).
    fn mark_checking(&self) {
        if let Ok(mut s) = self.status.lock() {
            s.checking = true;
        }
    }

    /// Relit si la clé du créateur est sur ce PC. Le trousseau ne se lit pas
    /// depuis une tâche asynchrone (sa bibliothèque lance son propre moteur
    /// et planterait).
    fn refresh_creator(&self) {
        let creator = release::stored_creator(&Keychain).is_some();
        if let Ok(mut s) = self.status.lock() {
            s.creator = creator;
        }
    }

    /// Garde une fiche vérifiée si elle apporte quelque chose : version plus
    /// récente, ou même version mais contre-signée pour les versions d'avant
    /// (pour la leur transmettre).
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

    /// La clé du créateur (lettres « Un mot au créateur ») : gardée
    /// seulement si c'est la bonne. Elle ne permet pas de publier.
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

    /// Transition, sur le PC du créateur et à la main : ajoute la signature de
    /// l'ancienne clé à la dernière version validée sur GitHub, pour que les
    /// versions d'avant (qui ne connaissent que cette clé) l'acceptent. Ne
    /// peut rien signer d'autre qu'une fiche déjà signée par GitHub.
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

    /// Cherche une nouvelle version à la source choisie. GitHub d'abord (sauf
    /// pendant sa pause de 24 h, que la recherche demandée à la main ignore) ;
    /// s'il ne répond pas, les autres Veldra.
    async fn check(&self, peers: &PeerList, manual: bool) {
        let Ok(_busy) = self.busy.try_lock() else {
            // Une recherche ou un téléchargement est déjà en cours : c'est
            // elle qui remettra `checking` à faux en finissant.
            return;
        };
        if let Ok(mut s) = self.status.lock() {
            s.checking = true;
            // L'erreur d'une recherche précédente ne vaut plus : celle-ci
            // la remettra si le souci est toujours là.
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
            Source::Pair if self.peers_due(manual) => self.check_peers(peers).await,
            Source::Pair => "",
            Source::Aucune => {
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

    /// Les autres Veldra : à chaque recherche manuelle, sinon au plus toutes
    /// les 30 minutes.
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

    /// Demande la dernière Release à GitHub. Vrai si GitHub a donné une
    /// version signée ; faux sinon (les autres Veldra prennent alors le relais).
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
                    eprintln!("mise à jour : GitHub injoignable ({e}), pause de 24 h");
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
            // Le dépôt répond, mais sans version signée lisible pour ce
            // système : les autres Veldra sont consultés aussi, au cas où.
            if let Ok(mut s) = self.status.lock() {
                s.github = None;
                if s.state == "erreur" {
                    s.state = "a_jour";
                    s.message.clear();
                }
            }
            // Serveur : une version du serveur seul peut quand même venir.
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
        // Serveur : la plus récente des deux, version de l'application ou
        // version du serveur seul (publiée sans toucher à l'application).
        let best = match server.as_ref() {
            Some((_, s)) if s.release.body.build > found.release.body.build => s,
            _ => &found,
        };
        self.prepare_found(&client, best, &platform).await;
        true
    }

    /// Prépare une version trouvée sur GitHub si elle est à prendre.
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

    /// Un PC avec fenêtre ne prend jamais un paquet sans la fenêtre (version
    /// du serveur seul arrivée par erreur) : service et fenêtre doivent
    /// rester de la même version.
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

    /// Serveur : dernière version du serveur seul publiée sur GitHub, et
    /// l'historique des versions pour la fenêtre. Une erreur ici n'empêche
    /// pas la recherche habituelle.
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
                eprintln!("mise à jour du serveur : {e}");
                None
            }
        }
    }

    /// Demande la dernière version aux autres Veldra. Renvoie « pair » si au
    /// moins l'un d'eux a donné une fiche signée, « » sinon.
    async fn check_peers(&self, peers: &PeerList) -> &'static str {
        // Les pairs joints par un tunnel ont une adresse de bouclage
        // (127.0.0.1:port) : elles ne sont pas filtrées ici.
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
            return via; // Pas encore de version pour ce système.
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

    /// Télécharge et vérifie les fichiers d'une version plus récente, puis
    /// l'installe (installation automatique, relais) ou attend le clic
    /// « Installer ».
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

    /// L'utilisateur a cliqué sur « Installer » : la version prête remplace
    /// la version en cours, puis le service redémarre.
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

    /// Dossier où installer et fichiers à remplacer, ou `None` quand ce PC
    /// ne s'installe pas tout seul.
    fn target(&self, mut package: Package) -> Option<(PathBuf, Package)> {
        let dir = apply::install_dir()?;
        // Un relais n'a que le service : pas de fenêtre à installer.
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
        eprintln!("mise à jour : version {label} installée, redémarrage");
        restart_soon(&ready.dir);
        Ok(())
    }
}

fn short(commit: &str) -> String {
    commit.chars().take(7).collect()
}

impl Updater {
    /// Un fichier de la dernière version pour un autre système (le service
    /// Linux d'un relais installé depuis Windows, par exemple), pris dans
    /// les fichiers de ce PC ou demandé aux autres Veldra, empreinte vérifiée.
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

/// Vérifie tout de suite (bouton « Rechercher une mise à jour », nouvelle
/// source choisie) : GitHub est essayé même pendant sa pause. La fenêtre
/// suit ensuite `checking` et `checks` dans l'état.
pub fn check_now(rt: &tokio::runtime::Handle, updater: Arc<Updater>, peers: PeerList) {
    if updater.status().enabled && updater.source() != Source::Aucune {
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

/// Relance le service sur place (réglage réseau changé, VPN coupé ou revenu).
pub(crate) fn restart_in_place() {
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(std::path::Path::to_path_buf))
    {
        restart_soon(&dir);
    }
}

/// Relance le service sur ses nouveaux fichiers. Sous Linux, systemd le
/// relance de lui-même, et launchd sous macOS ; sinon (Windows, ou macOS
/// sans démarrage automatique), un nouveau `veldrad` attend que l'ancien
/// ait libéré le port.
fn restart_soon(dir: &std::path::Path) {
    let exe = dir.join(format!("veldrad{}", std::env::consts::EXE_SUFFIX));
    // launchd donne à ses agents leur étiquette dans XPC_SERVICE_NAME.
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
        u.set_choice(Some(Source::Pair), None).unwrap();
        let again = Updater::in_dir(dir);
        assert_eq!(
            again.choice(),
            Choice {
                source: Source::Pair,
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
        // Gardée après un redémarrage.
        let again = Updater::in_dir(dir.clone());
        assert_eq!(again.status().github_pause_until, until);
        // GitHub rechoisi à la main : la pause est levée.
        again.set_choice(Some(Source::Github), None).unwrap();
        assert!(!again.github_paused());
        assert_eq!(Updater::in_dir(dir.clone()).status().github_pause_until, 0);
        // Une pause déjà finie est ignorée.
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
