//! The user's seedbox (qBittorrent WebUI, Transmission RPC, Deluge
//! web, rTorrent XML-RPC or ruTorrent): torrent state, speeds, ratio and free space, sending a
//! magnet, and publishing to the catalog a torrent already on the seedbox (see
//! `publish`). The address and the identifier are in `seedbox.json`; the
//! password stays in the system keychain, never in a file.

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
    /// rTorrent, directly or behind ruTorrent.
    Rtorrent,
}

/// Saved setting (without the password).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    pub kind: Kind,
    /// Address of the web interface, for example `https://my-seedbox.net:8080/qbittorrent/`.
    pub url: String,
    #[serde(default)]
    pub username: String,
}

/// A seedbox torrent, presented the same way for all software.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Torrent {
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// From 0 to 1.
    pub progress: f64,
    pub down_bps: u64,
    pub up_bps: u64,
    pub ratio: f64,
    /// "telechargement", "partage", "pause", "verification", "attente" or "erreur".
    pub state: &'static str,
    /// Published to the Veldra Mesh catalog (filled by the API, not by the software).
    pub published: bool,
}

/// What is needed to publish a seedbox torrent: its content, its
/// trackers and whether it is private.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub hash: String,
    pub name: String,
    pub size: u64,
    /// From 0 to 1.
    pub progress: f64,
    /// `None`: the software does not say (qBittorrent 4.x); the trackers
    /// then decide.
    pub private: Option<bool>,
    pub trackers: Vec<String>,
    /// Path (inside the torrent) and size of each file.
    pub files: Vec<(String, u64)>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    pub down_bps: u64,
    pub up_bps: u64,
    pub free_bytes: Option<u64>,
    pub uploaded: u64,
    pub downloaded: u64,
    /// Global ratio: uploaded / downloaded.
    pub ratio: Option<f64>,
    pub torrents: Vec<Torrent>,
}

/// Session tokens kept between two calls (cookie or RPC identifier),
/// one per target: the seedbox, and this PC's torrent software ("Where to download").
static SESSION: Mutex<Vec<(&'static str, String)>> = Mutex::new(Vec::new());

thread_local! {
    /// Target of the current call; `block_on` runs the driver on this thread.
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

/// Verifies and cleans the address: http or https, with a host name, ending in "/".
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

/// Forgets a target's session token (address or password changed).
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

/// What we ask the seedbox.
pub enum Ask<'a> {
    Status,
    Add(&'a str),
    /// Content of a torrent (its fingerprint), to publish it.
    Details(&'a str),
}

pub enum Answer {
    Status(Status),
    Added,
    Details(Details),
}

/// Queries the registered seedbox (blocking call, outside tokio).
pub fn run(rt: &tokio::runtime::Handle, ask: Ask<'_>) -> Result<Answer, String> {
    let config = load().ok_or("Aucune seedbox n'est configurée.")?;
    let password = password()?;
    run_with(rt, SEEDBOX_SLOT, &config, &password, ask)
}

/// Queries a torrent software described by `config` (the seedbox or a
/// software on this PC); `slot` separates the session tokens of the two.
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

/// Readable message for a network error.
fn net_error(e: reqwest::Error) -> String {
    let https = e.url().is_some_and(|u| u.scheme() == "https");
    // The precise cause (certificate, dropped connection...) is only visible in
    // the chain of source errors.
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

/// Validates a magnet link before sending it.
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

/// v1 fingerprint (40 hexadecimal characters), in lowercase.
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
        // Texts surveyed against qbittorrent-nox 5.3.1 (Docker).
        let cert = "source: hyper_util::client::legacy::Error(Connect, Custom { kind: Other, error: Custom { kind: InvalidData, error: InvalidCertificate(Other(OtherError(CaUsedAsEndEntity))) } })";
        assert!(net_message(cert, true, false, true, false).contains("Certificat"));
        let http_on_https = "source: hyper_util::client::legacy::Error(SendRequest, hyper::Error(IncompleteMessage))";
        assert!(net_message(http_on_https, false, false, false, false).contains("https://"));
        let refused = r#"ConnectError("tcp connect error", 10.0.0.2:8080, Os { code: 111, kind: ConnectionRefused, message: "Connection refused" })"#;
        assert!(net_message(refused, false, false, true, false).contains("127.0.0.1"));
        assert!(net_message("", true, true, false, false).contains("http://"));
        assert!(net_message("", false, false, false, false).contains("http:// ou https://"));
    }

    /// Publication against a real seedbox (Docker):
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
