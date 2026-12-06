//! Mises à jour : compilées et signées sur GitHub, vérifiées partout.
//!
//! - Chaque version est compilée par le workflow « Paquets », puis signée
//!   avec une clé de publication qui n'existe que dans GitHub, après
//!   validation manuelle du créateur (voir `veldra_core::release`). Aucun PC,
//!   pas même celui du créateur, ne publie de version.
//! - Par défaut, le service lit les Releases GitHub (voir `github`). Si
//!   GitHub ne répond pas, il demande aux autres Veldra (`/v1/maj`) : la
//!   fiche de version et les fichiers y sont vérifiés exactement de la même
//!   façon (signature, empreinte SHA-256, numéro plus récent).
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
const CHECK_EVERY: Duration = Duration::from_secs(30 * 60);
const MAX_RELEASE_BYTES: usize = 256 * 1024;
/// Code de sortie qui demande au démarrage automatique de relancer le service.
const RESTART_CODE: i32 = 75;
/// Échecs de suite (GitHub injoignable) avant de repasser au pair à pair.
const GITHUB_FAILURES_BEFORE_OFF: u32 = 3;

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
    ready: Mutex<Option<Ready>>,
    /// Version déjà annoncée sur l'Accueil (une seule notification par version).
    notified: AtomicU64,
}

impl Updater {
    pub fn new() -> Arc<Self> {
        if let Some(dir) = apply::install_dir() {
            apply::cleanup(&dir);
        }
        let updater = Self::in_dir(veldra_core::paths::data_dir().join("maj"));
        updater.refresh_creator();
        updater
    }

    /// Sans trousseau ni nettoyage du dossier d'installation (tests).
    pub fn in_dir(dir: std::path::PathBuf) -> Arc<Self> {
        let source_file = source::file(&dir);
        let chosen = source::load(&source_file);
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
            ..Status::default()
        };
        Arc::new(Self {
            store,
            status: Mutex::new(status),
            busy: tokio::sync::Mutex::new(()),
            source_file,
            choice: Mutex::new(chosen),
            github_failures: AtomicU32::new(0),
            ready: Mutex::new(None),
            notified: AtomicU64::new(0),
        })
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

    /// Le dépôt GitHub a disparu ou reste injoignable : on garde le pair à
    /// pair (même signature exigée), et on prévient l'utilisateur sur l'Accueil.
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
            s.checked_at = crate::import::text::now();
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

    /// Cherche une nouvelle version à la source choisie. GitHub d'abord ; s'il
    /// ne répond pas, les autres Veldra.
    async fn check(&self, peers: &PeerList) {
        let Ok(_busy) = self.busy.try_lock() else {
            return; // Une recherche ou un téléchargement est déjà en cours.
        };
        match self.source() {
            Source::Github => {
                if !self.check_github().await {
                    self.check_peers(peers).await;
                }
            }
            Source::Pair => self.check_peers(peers).await,
            Source::Aucune => {
                self.set("desactivees", "");
                self.checked();
            }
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
        let found = github::latest(&client, &platform).await;
        self.checked();
        let found = match found {
            Ok(found) => {
                self.github_failures.store(0, Ordering::Relaxed);
                found
            }
            Err(github::Failure::RepoGone) => {
                self.github_off("dépôt introuvable");
                return false;
            }
            Err(github::Failure::Unreachable(e)) => {
                let n = self.github_failures.fetch_add(1, Ordering::Relaxed) + 1;
                if n >= GITHUB_FAILURES_BEFORE_OFF {
                    self.github_off(&e);
                } else {
                    self.set(
                        "erreur",
                        format!("GitHub injoignable ({n}/{GITHUB_FAILURES_BEFORE_OFF}) : {e}"),
                    );
                }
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
        if found.release.newer_than(release::current_build()) {
            let package = found.release.package(&platform).cloned();
            if let Some(package) = package {
                let latest = Latest::of(&found.release);
                if let Err(e) = self
                    .prepare(package, latest, Origin::Github(&client, &found))
                    .await
                {
                    self.set("erreur", e);
                }
            }
        }
        true
    }

    /// Demande la dernière version aux autres Veldra.
    async fn check_peers(&self, peers: &PeerList) {
        // Les pairs joints par un tunnel ont une adresse de bouclage
        // (127.0.0.1:port) : elles ne sont pas filtrées ici.
        let list: Vec<_> = peers.read().map(|p| p.clone()).unwrap_or_default();
        let client = match crate::vpn::client()
            .timeout(Duration::from_secs(20))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let mut best = self.store.release();
        let mut holders = Vec::new();
        for peer in list.iter().take(50) {
            let Ok(r) = fetch_release(&client, &format!("http://{peer}/v1/maj")).await else {
                continue;
            };
            if r.verify().is_err() {
                continue;
            }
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
        let Some(best) = best else { return };
        self.remember(&best);
        if !best.newer_than(release::current_build()) {
            return;
        }
        let Some(package) = best.package(&release::platform()).cloned() else {
            return; // Pas encore de version pour ce système.
        };
        if let Err(e) = github::check_package(&package) {
            return self.set("erreur", e);
        }
        if let Err(e) = self
            .prepare(package, Latest::of(&best), Origin::Peers(&client, &holders))
            .await
        {
            self.set("erreur", e);
        }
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
        if self.choice().auto || crate::relais::active() {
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
        if crate::relais::active() {
            package.files.retain(|f| f.name.starts_with("veldrad"));
        }
        Some((dir, package))
    }

    fn apply(&self, ready: &Ready) -> Result<(), String> {
        let label = short(&ready.latest.commit);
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
                updater.check(&peers).await;
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Vérifie tout de suite (bouton « Rechercher une mise à jour »).
pub fn check_now(rt: &tokio::runtime::Handle, updater: Arc<Updater>, peers: PeerList) {
    rt.spawn(async move { updater.check(&peers).await });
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
    fn rien_a_installer_sans_accord_prepare() {
        let u = Updater::in_dir(tempfile::tempdir().unwrap().keep());
        assert!(u.install_ready().is_err());
        let s = u.status();
        assert_eq!(s.source, "github");
        assert!(!s.auto);
        assert!(s.pending.is_none());
    }

    #[test]
    fn choix_garde() {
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
}
