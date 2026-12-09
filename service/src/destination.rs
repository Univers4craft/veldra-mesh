//! « Où télécharger » : ce que fait le bouton Télécharger d'une fiche.
//!
//! - `veldra` : le moteur intégré (défaut) ;
//! - `client` : un logiciel torrent de ce PC, par son interface web
//!   (qBittorrent, Deluge, Transmission : mêmes pilotes que la seedbox) ou en
//!   ouvrant le lien magnet avec le logiciel du système (fait par le client
//!   Tauri, pas par le service, qui peut tourner sans écran) ;
//! - `seedbox` : la seedbox déjà configurée ;
//! - `demander` : un menu à chaque clic.
//!
//! Le réglage est dans `destination.json` ; le mot de passe de l'interface web
//! reste dans le trousseau du système, jamais dans un fichier.
//!
//! Routes :
//! - `GET /v1/destination` : réglage (sans mot de passe) ;
//! - `PUT /v1/destination` : `{mode?, client?: {software?, how?, url?, username?, password?}}` ;
//! - `POST /v1/destination/tester` : contacte le logiciel du PC ;
//! - `POST /v1/destination/envoyer` : `{magnet}` ajouté dans le logiciel du PC.

use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::{Method, Request};
use veldra_core::keychain::Keychain;
use veldra_core::secrets::SecretStore;

use crate::api::{body, Reply};
use crate::seedbox::{self, Ask, Kind};

const FILE: &str = "destination.json";
const SECRET: &str = "client:password";
const SLOT: &str = "client";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    #[default]
    Veldra,
    Client,
    Seedbox,
    #[serde(rename = "demander")]
    Request,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Software {
    #[default]
    Qbittorrent,
    Deluge,
    Transmission,
    /// µTorrent ou BitTorrent : leur interface web n'est pas gérée.
    Utorrent,
    #[serde(rename = "autre")]
    Other,
}

impl Software {
    fn kind(self) -> Option<Kind> {
        match self {
            Software::Qbittorrent => Some(Kind::Qbittorrent),
            Software::Deluge => Some(Kind::Deluge),
            Software::Transmission => Some(Kind::Transmission),
            Software::Utorrent | Software::Other => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum How {
    #[default]
    Webui,
    #[serde(rename = "systeme")]
    System,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Client {
    #[serde(default)]
    pub software: Software,
    #[serde(default)]
    pub how: How,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub username: String,
    /// Le dernier test a réussi (remis à faux quand l'adresse change).
    #[serde(default)]
    pub last_ok: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub mode: Mode,
    #[serde(default)]
    pub client: Client,
}

impl Config {
    /// Un logiciel sans interface web gérée passe toujours par le système.
    fn normalized(mut self) -> Self {
        if self.client.software.kind().is_none() {
            self.client.how = How::System;
        }
        self
    }
}

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

pub fn load() -> Config {
    std::fs::read(path())
        .ok()
        .and_then(|raw| serde_json::from_slice::<Config>(&raw).ok())
        .unwrap_or_default()
        .normalized()
}

fn save(config: &Config) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    veldra_core::fsutil::write_private(&path(), &raw)
        .map_err(|_| "Impossible d'enregistrer le réglage « Où télécharger ».".to_owned())
}

fn has_password() -> bool {
    matches!(Keychain.get(SECRET), Ok(Some(_)))
}

#[derive(Deserialize, Default)]
struct ClientPatch {
    software: Option<Software>,
    how: Option<How>,
    url: Option<String>,
    username: Option<String>,
    /// Absent ou vide : on garde le mot de passe déjà enregistré.
    password: Option<String>,
}

#[derive(Deserialize)]
struct Patch {
    mode: Option<Mode>,
    client: Option<ClientPatch>,
}

#[derive(Deserialize)]
struct Send {
    magnet: String,
}

/// Applique une modification ; renvoie le mot de passe à ranger, s'il y en a un.
fn apply(config: &mut Config, patch: Patch) -> Result<Option<String>, String> {
    if let Some(mode) = patch.mode {
        config.mode = mode;
    }
    let Some(c) = patch.client else {
        return Ok(None);
    };
    let before = config.client.clone();
    if let Some(s) = c.software {
        config.client.software = s;
    }
    if let Some(h) = c.how {
        config.client.how = h;
    }
    if let Some(url) = c.url {
        let url = url.trim();
        config.client.url = if url.is_empty() {
            String::new()
        } else {
            seedbox::clean_url(url).map_err(|e| e.replace("de la seedbox", "du logiciel"))?
        };
    }
    if let Some(u) = c.username {
        config.client.username = u.trim().chars().take(200).collect();
    }
    let password = c.password.filter(|p| !p.is_empty());
    if password.as_ref().is_some_and(|p| p.len() > 1024) {
        return Err("Mot de passe trop long.".into());
    }
    if config.client.software != before.software
        || config.client.url != before.url
        || config.client.username != before.username
        || password.is_some()
    {
        config.client.last_ok = false;
    }
    Ok(password)
}

/// Les messages des pilotes parlent de « la seedbox » : ici c'est le logiciel du PC.
fn local_words(message: String) -> String {
    message
        .replace(
            "Certificat HTTPS de la seedbox",
            "Certificat HTTPS du logiciel",
        )
        .replace("de la seedbox", "du logiciel")
        .replace("La seedbox", "Le logiciel")
        .replace("la seedbox", "le logiciel")
        .replace("Seedbox injoignable", "Logiciel injoignable")
        .replace(
            "la machine qui l'héberge",
            "ce PC (le logiciel est-il ouvert ?)",
        )
}

/// Contacte le logiciel du PC par son interface web.
fn ask_client(
    rt: &tokio::runtime::Handle,
    config: &Config,
    ask: Ask<'_>,
) -> Result<seedbox::Answer, String> {
    let c = &config.client;
    let kind =
        c.software.kind().filter(|_| c.how == How::Webui).ok_or(
            "Ce logiciel reçoit les liens magnet par le système, pas par son interface web.",
        )?;
    if c.url.is_empty() {
        return Err("Indiquez d'abord l'adresse de l'interface web du logiciel.".into());
    }
    let password = Keychain
        .get(SECRET)
        .map_err(|e| e.to_string())?
        .unwrap_or_default();
    let target = seedbox::Config {
        kind,
        url: c.url.clone(),
        username: c.username.clone(),
    };
    seedbox::run_with(rt, SLOT, &target, &password, ask).map_err(local_words)
}

fn config_json(config: &Config) -> serde_json::Value {
    let c = &config.client;
    json!({
        "mode": config.mode,
        "client": {
            "software": c.software,
            "how": c.how,
            "url": c.url,
            "username": c.username,
            "has_password": has_password(),
            "configured": !c.url.is_empty(),
            "last_ok": c.last_ok,
        },
    })
}

pub fn route(rt: &tokio::runtime::Handle, request: &mut Request, path: &[&str]) -> Reply {
    let bad = |e: String| (400, e);
    match (request.method().clone(), path) {
        (Method::Get, [""]) => Ok(config_json(&load())),
        (Method::Put, [""]) => {
            let patch: Patch = body(request)?;
            let mut config = load();
            let password = apply(&mut config, patch).map_err(bad)?;
            let config = config.normalized();
            save(&config).map_err(bad)?;
            if let Some(p) = password {
                Keychain.set(SECRET, &p).map_err(|e| bad(e.to_string()))?;
            }
            seedbox::reset_slot(SLOT);
            Ok(config_json(&config))
        }
        (Method::Post, ["tester"]) => {
            let mut config = load();
            let result = ask_client(rt, &config, Ask::Status);
            config.client.last_ok = result.is_ok();
            let _ = save(&config);
            result.map_err(|e| (502, e))?;
            Ok(json!({ "ok": true }))
        }
        (Method::Post, ["envoyer"]) => {
            let send: Send = body(request)?;
            let magnet = send.magnet.trim();
            seedbox::check_magnet(magnet).map_err(bad)?;
            ask_client(rt, &load(), Ask::Add(magnet)).map_err(|e| (502, e))?;
            Ok(json!({ "sent": true }))
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn patch(raw: &str) -> Patch {
        serde_json::from_str(raw).unwrap()
    }

    #[test]
    fn default_veldra_mesh() {
        let c = Config::default();
        assert_eq!(c.mode, Mode::Veldra);
        assert_eq!(c.client.software, Software::Qbittorrent);
        assert_eq!(c.client.how, How::Webui);
    }

    #[test]
    fn software_without_managed_interface_goes_through_the_system() {
        let mut c = Config::default();
        apply(
            &mut c,
            patch(r#"{"client":{"software":"utorrent","how":"webui"}}"#),
        )
        .unwrap();
        assert_eq!(c.normalized().client.how, How::System);
    }

    #[test]
    fn address_is_cleaned_and_test_forgotten() {
        let mut c = Config::default();
        c.client.last_ok = true;
        let pw = apply(
            &mut c,
            patch(r#"{"mode":"client","client":{"url":"127.0.0.1:8080","username":" admin ","password":"x"}}"#),
        )
        .unwrap();
        assert_eq!(pw.as_deref(), Some("x"));
        assert_eq!(c.mode, Mode::Client);
        assert_eq!(c.client.url, "http://127.0.0.1:8080/");
        assert_eq!(c.client.username, "admin");
        assert!(!c.client.last_ok);
        assert!(apply(&mut c, patch(r#"{"client":{"url":"ftp://pc"}}"#)).is_err());
    }

    #[test]
    fn changing_mode_keeps_the_test() {
        let mut c = Config::default();
        c.client.last_ok = true;
        apply(&mut c, patch(r#"{"mode":"seedbox"}"#)).unwrap();
        assert!(c.client.last_ok);
    }

    #[test]
    fn messages_talk_about_the_software() {
        let m = local_words("Impossible de joindre la seedbox : vérifiez l'adresse, le port et le pare-feu de la machine qui l'héberge.".into());
        assert!(!m.contains("seedbox"));
        assert!(m.contains("le logiciel est-il ouvert"));
    }

    /// Contre de vrais logiciels (Docker linuxserver) : chaque cible garde sa
    /// propre session, même quand la seedbox et le logiciel du PC alternent.
    /// `LIVE_QBT_PASS=… cargo test -p veldrad --bins live_clients -- --ignored`
    #[test]
    #[ignore]
    fn live_clients() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let qbt = seedbox::Config {
            kind: Kind::Qbittorrent,
            url: "http://127.0.0.1:8080/".into(),
            username: "admin".into(),
        };
        let qbt_pass = std::env::var("LIVE_QBT_PASS").unwrap();
        let tr = seedbox::Config {
            kind: Kind::Transmission,
            url: "http://127.0.0.1:9091/".into(),
            username: "admin".into(),
        };
        let dl = seedbox::Config {
            kind: Kind::Deluge,
            url: "http://127.0.0.1:8112/".into(),
            username: String::new(),
        };
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let magnet = |n: u8| format!("magnet:?xt=urn:btih:{seed:016x}{:024x}&dn=Essai{n}", n);
        for round in 0..2u8 {
            for (i, (cfg, pass)) in [(&qbt, qbt_pass.as_str()), (&tr, "secret"), (&dl, "deluge")]
                .into_iter()
                .enumerate()
            {
                // Le logiciel du PC, puis une « seedbox » d'un autre type.
                let n = round * 10 + i as u8 + 1;
                let sent = seedbox::run_with(rt.handle(), SLOT, cfg, pass, Ask::Add(&magnet(n)));
                assert!(sent.is_ok(), "{:?} : {:?}", cfg.kind, sent.err());
                let other = if i == 0 {
                    (&tr, "secret")
                } else {
                    (&qbt, qbt_pass.as_str())
                };
                let st = seedbox::run_with(rt.handle(), "seedbox", other.0, other.1, Ask::Status);
                assert!(st.is_ok(), "{:?} : {:?}", other.0.kind, st.err());
                match seedbox::run_with(rt.handle(), SLOT, cfg, pass, Ask::Status).unwrap() {
                    seedbox::Answer::Status(st) => {
                        println!("{:?} : {} torrents", cfg.kind, st.torrents.len());
                        assert!(!st.torrents.is_empty());
                    }
                    _ => panic!("état attendu"),
                }
            }
        }
        // Torrent déjà présent (qBittorrent répond 409).
        let again = seedbox::run_with(rt.handle(), SLOT, &qbt, &qbt_pass, Ask::Add(&magnet(1)))
            .map_err(local_words);
        println!("déjà présent : {:?}", again.as_ref().err());
        assert!(again.is_err_and(|e| e.contains("déjà")));
        // Mauvais mot de passe : message qui parle du logiciel.
        let refused = seedbox::run_with(rt.handle(), SLOT, &tr, "faux", Ask::Status)
            .map_err(local_words)
            .err()
            .unwrap();
        println!("refus : {refused}");
        assert!(refused.contains("logiciel"));
    }
}
