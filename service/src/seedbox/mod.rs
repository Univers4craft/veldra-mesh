//! Seedbox de l'utilisateur (qBittorrent WebUI, Transmission RPC, Deluge
//! web, rTorrent XML-RPC ou ruTorrent) : état des torrents, débits, ratio et place libre, envoi d'un
//! magnet, et publication au catalogue d'un torrent déjà sur la seedbox (voir
//! `publish`). L'adresse et l'identifiant sont dans `seedbox.json` ; le mot de
//! passe reste dans le trousseau du système, jamais dans un fichier.

pub mod api;
mod deluge;
pub mod publish;
mod qbittorrent;
mod rtorrent;
mod transmission;

use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use veldra_core::keychain::Keychain;
use veldra_core::secrets::SecretStore;

const FILE: &str = "seedbox.json";
const SECRET: &str = "seedbox:password";
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Qbittorrent,
    Transmission,
    Deluge,
    /// rTorrent, directement ou derrière ruTorrent.
    Rtorrent,
}

/// Réglage enregistré (sans le mot de passe).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub kind: Kind,
    /// Adresse de l'interface web, par exemple `https://ma-seedbox.net:8080/qbittorrent/`.
    pub url: String,
    #[serde(default)]
    pub username: String,
}

/// Un torrent de la seedbox, présenté de la même façon pour tous les logiciels.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Torrent {
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// De 0 à 1.
    pub progress: f64,
    pub down_bps: u64,
    pub up_bps: u64,
    pub ratio: f64,
    /// « telechargement », « partage », « pause », « verification », « attente » ou « erreur ».
    pub state: &'static str,
    /// Publié au catalogue de Veldra Mesh (rempli par l'API, pas par le logiciel).
    pub published: bool,
}

/// Ce qu'il faut pour publier un torrent de la seedbox : son contenu, ses
/// trackers et s'il est privé.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// De 0 à 1.
    pub progress: f64,
    /// `None` : le logiciel ne le dit pas (qBittorrent 4.x) ; les trackers
    /// tranchent alors.
    pub private: Option<bool>,
    pub trackers: Vec<String>,
    /// Chemin (dans le torrent) et taille de chaque fichier.
    pub files: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub down_bps: u64,
    pub up_bps: u64,
    pub free_bytes: Option<u64>,
    pub uploaded: u64,
    pub downloaded: u64,
    /// Ratio global : envoyé / reçu.
    pub ratio: Option<f64>,
    pub torrents: Vec<Torrent>,
}

/// Jetons de session gardés entre deux appels (cookie ou identifiant RPC),
/// un par cible : la seedbox, et le logiciel torrent de ce PC (« Où télécharger »).
static SESSION: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());

thread_local! {
    /// Cible de l'appel en cours ; `block_on` exécute le pilote sur ce fil.
    static SLOT: std::cell::Cell<&'static str> = const { std::cell::Cell::new(SEEDBOX_SLOT) };
}

const SEEDBOX_SLOT: &str = "seedbox";

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

pub fn load() -> Option<Config> {
    let raw = std::fs::read(path()).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// Vérifie et nettoie l'adresse : http ou https, avec un nom d'hôte, finie par « / ».
pub fn clean_url(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    let with_scheme = if raw.contains("://") {
        raw.to_owned()
    } else {
        format!("http://{raw}")
    };
    let mut url =
        url::Url::parse(&with_scheme).map_err(|_| "Adresse de la seedbox invalide.".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err("L'adresse doit commencer par http:// ou https://.".into());
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(
            "Mettez l'identifiant et le mot de passe dans leurs champs, pas dans l'adresse.".into(),
        );
    }
    url.set_query(None);
    url.set_fragment(None);
    if !url.path().ends_with('/') {
        let p = format!("{}/", url.path());
        url.set_path(&p);
    }
    Ok(url.to_string())
}

pub fn save(config: &Config, password: Option<&str>) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    veldra_core::fsutil::write_private(&path(), &raw)
        .map_err(|_| "Impossible d'enregistrer la seedbox.".to_owned())?;
    if let Some(p) = password {
        Keychain.set(SECRET, p).map_err(|e| e.to_string())?;
    }
    reset_session();
    Ok(())
}

pub fn forget() -> Result<(), String> {
    let _ = std::fs::remove_file(path());
    reset_session();
    Keychain.delete(SECRET).map_err(|e| e.to_string())
}

pub fn has_password() -> bool {
    matches!(Keychain.get(SECRET), Ok(Some(_)))
}

fn password() -> Result<String, String> {
    Ok(Keychain
        .get(SECRET)
        .map_err(|e| e.to_string())?
        .unwrap_or_default())
}

fn reset_session() {
    reset_slot(SEEDBOX_SLOT);
}

/// Oublie le jeton de session d'une cible (adresse ou mot de passe changé).
pub fn reset_slot(slot: &'static str) {
    SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(s, _)| *s != slot);
}

fn session() -> Option<String> {
    let slot = SLOT.with(|s| s.get());
    SESSION
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(s, _)| *s == slot)
        .map(|(_, t)| t.clone())
}

fn set_session(token: Option<String>) {
    let slot = SLOT.with(|s| s.get());
    let mut all = SESSION.lock().unwrap_or_else(|e| e.into_inner());
    all.retain(|(s, _)| *s != slot);
    if let Some(t) = token {
        all.push((slot, t));
    }
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(TIMEOUT)
        .connect_timeout(Duration::from_secs(6))
        .user_agent("VeldraMesh")
        .build()
        .map_err(|e| e.to_string())
}

/// Ce qu'on demande à la seedbox.
pub enum Ask<'a> {
    Status,
    Add(&'a str),
    /// Contenu d'un torrent (son empreinte), pour le publier.
    Details(&'a str),
}

pub enum Answer {
    Status(Status),
    Added,
    Details(Details),
}

/// Interroge la seedbox enregistrée (appel bloquant, hors de tokio).
pub fn run(rt: &tokio::runtime::Handle, ask: Ask<'_>) -> Result<Answer, String> {
    let config = load().ok_or("Aucune seedbox n'est configurée.")?;
    let password = password()?;
    run_with(rt, SEEDBOX_SLOT, &config, &password, ask)
}

/// Interroge un logiciel torrent décrit par `config` (la seedbox ou un
/// logiciel de ce PC) ; `slot` sépare les jetons de session des deux.
pub fn run_with(
    rt: &tokio::runtime::Handle,
    slot: &'static str,
    config: &Config,
    password: &str,
    ask: Ask<'_>,
) -> Result<Answer, String> {
    let client = client()?;
    let base = url::Url::parse(&config.url).map_err(|_| "Adresse de la seedbox invalide.")?;
    let login = Login {
        client: &client,
        base: &base,
        user: &config.username,
        password,
    };
    let previous = SLOT.with(|s| s.replace(slot));
    let answer = rt.block_on(async {
        match config.kind {
            Kind::Qbittorrent => qbittorrent::run(&login, ask).await,
            Kind::Transmission => transmission::run(&login, ask).await,
            Kind::Deluge => deluge::run(&login, ask).await,
            Kind::Rtorrent => rtorrent::run(&login, ask).await,
        }
    });
    SLOT.with(|s| s.set(previous));
    answer
}

pub(crate) struct Login<'a> {
    pub client: &'a reqwest::Client,
    pub base: &'a url::Url,
    pub user: &'a str,
    pub password: &'a str,
}

impl Login<'_> {
    fn url(&self, path: &str) -> Result<url::Url, String> {
        self.base
            .join(path)
            .map_err(|_| "Adresse de la seedbox invalide.".to_owned())
    }
}

/// Message lisible pour une erreur réseau.
fn net_error(e: reqwest::Error) -> String {
    let https = e.url().is_some_and(|u| u.scheme() == "https");
    // La cause précise (certificat, connexion coupée…) n'est visible que dans
    // la chaîne des erreurs sources.
    let detail = format!("{e:?}");
    net_message(
        &detail,
        https,
        e.is_timeout(),
        e.is_connect(),
        e.is_decode(),
    )
}

fn net_message(detail: &str, https: bool, timeout: bool, connect: bool, decode: bool) -> String {
    let has = |words: &[&str]| words.iter().any(|w| detail.contains(w));
    if has(&[
        "InvalidCertificate",
        "UnknownIssuer",
        "CaUsedAsEndEntity",
        "certificate",
    ]) {
        "Certificat HTTPS de la seedbox refusé (auto-signé, expiré ou pour un autre nom). \
         Sur le réseau local, désactivez HTTPS dans les options de la WebUI et utilisez \
         http:// ; sinon installez un certificat valide."
            .into()
    } else if !https && has(&["IncompleteMessage", "ConnectionReset", "connection closed"]) {
        "La seedbox a coupé la connexion : sa WebUI est sans doute en HTTPS. \
         Essayez l'adresse avec https://."
            .into()
    } else if https
        && has(&[
            "InvalidContentType",
            "InvalidMessage",
            "CorruptMessage",
            "HandshakeFailure",
        ])
    {
        "La seedbox ne parle pas HTTPS sur ce port : essayez l'adresse avec http://.".into()
    } else if has(&["ConnectionRefused"]) {
        "La seedbox refuse la connexion sur ce port : vérifiez le port, et que la WebUI \
         écoute sur le réseau (adresse « * » ou celle du PC, pas 127.0.0.1)."
            .into()
    } else if timeout && https {
        "La seedbox ne répond pas (délai dépassé). Si sa WebUI n'est pas en HTTPS, \
         essayez l'adresse avec http://."
            .into()
    } else if timeout {
        "La seedbox ne répond pas (délai dépassé) : vérifiez l'adresse, le port \
         et le pare-feu de la machine qui l'héberge."
            .into()
    } else if connect {
        "Impossible de joindre la seedbox : vérifiez l'adresse, le port et le pare-feu \
         de la machine qui l'héberge."
            .into()
    } else if decode {
        "Réponse inattendue : est-ce le bon logiciel et la bonne adresse ?".into()
    } else {
        "Seedbox injoignable : vérifiez l'adresse (http:// ou https://) et le port.".into()
    }
}

fn bad_login() -> String {
    "La seedbox refuse l'identifiant ou le mot de passe.".into()
}

/// Valide un lien magnet avant de l'envoyer.
pub fn check_magnet(magnet: &str) -> Result<(), String> {
    let ok = magnet.starts_with("magnet:?")
        && magnet.len() < 8192
        && magnet.to_ascii_lowercase().contains("xt=urn:btih:");
    if ok {
        Ok(())
    } else {
        Err("Ce n'est pas un lien magnet valide.".into())
    }
}

/// Empreinte v1 (40 caractères hexadécimaux), en minuscules.
pub fn check_hash(hash: &str) -> Result<String, String> {
    let hash = hash.trim();
    if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(hash.to_ascii_lowercase())
    } else {
        Err("Empreinte de torrent invalide (torrent BitTorrent v2 seul ?).".into())
    }
}

fn ratio(up: u64, down: u64) -> Option<f64> {
    (down > 0).then(|| up as f64 / down as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_cleaned() {
        assert_eq!(
            clean_url("box.example:8080").unwrap(),
            "http://box.example:8080/"
        );
        assert_eq!(
            clean_url("https://box.example/qbittorrent?x=1#y").unwrap(),
            "https://box.example/qbittorrent/"
        );
        assert!(clean_url("ftp://box.example").is_err());
        assert!(clean_url("https://moi:secret@box.example").is_err());
    }

    #[test]
    fn network_errors_are_explained() {
        // Textes relevés contre qbittorrent-nox 5.3.1 (Docker).
        let cert = "source: hyper_util::client::legacy::Error(Connect, Custom { kind: Other, error: Custom { kind: InvalidData, error: InvalidCertificate(Other(OtherError(CaUsedAsEndEntity))) } })";
        assert!(net_message(cert, true, false, true, false).contains("Certificat"));
        let http_on_https = "source: hyper_util::client::legacy::Error(SendRequest, hyper::Error(IncompleteMessage))";
        assert!(net_message(http_on_https, false, false, false, false).contains("https://"));
        let refused = r#"ConnectError("tcp connect error", 10.0.0.2:8080, Os { code: 111, kind: ConnectionRefused, message: "Connection refused" })"#;
        assert!(net_message(refused, false, false, true, false).contains("127.0.0.1"));
        assert!(net_message("", true, true, false, false).contains("http://"));
        assert!(net_message("", false, false, false, false).contains("http:// ou https://"));
    }

    /// Publication contre une vraie seedbox (Docker) :
    /// `SBX_KIND=qbittorrent SBX_URL=http://172.17.0.2:8080/ SBX_USER=admin SBX_PASS=… SBX_HASH=… cargo test -p veldrad live_details -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn live_details() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let kind: Kind = serde_json::from_value(serde_json::json!(env("SBX_KIND"))).unwrap();
        let base = url::Url::parse(&clean_url(&env("SBX_URL")).unwrap()).unwrap();
        let client = client().unwrap();
        let (user, password) = (env("SBX_USER"), env("SBX_PASS"));
        let login = Login {
            client: &client,
            base: &base,
            user: &user,
            password: &password,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        for hash in env("SBX_HASH").split(',') {
            let ask = Ask::Details(hash);
            let answer = rt.block_on(async {
                match kind {
                    Kind::Qbittorrent => qbittorrent::run(&login, ask).await,
                    Kind::Transmission => transmission::run(&login, ask).await,
                    Kind::Deluge => deluge::run(&login, ask).await,
                    Kind::Rtorrent => rtorrent::run(&login, ask).await,
                }
            });
            match answer {
                Ok(Answer::Details(d)) => {
                    println!("{d:?}");
                    let listing = publish::body(&d, None, "Testeur", &"a".repeat(64));
                    println!("  → {:?}", listing.map(|b| (b.category, b.title, b.magnet)));
                }
                Ok(_) => unreachable!(),
                Err(e) => println!("{hash} : {e}"),
            }
        }
    }

    #[test]
    fn magnets_are_checked() {
        assert!(
            check_magnet("magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567").is_ok()
        );
        assert!(check_magnet("https://example.org/a.torrent").is_err());
    }
}
