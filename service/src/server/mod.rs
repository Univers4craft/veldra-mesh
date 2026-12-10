//! Settings › Server: the user's relay server.
//!
//! The user gives the address, port, identifier and a password
//! or an SSH key. The service connects to it over SSH, installs a Veldra Mesh
//! relay there (this same service, without a window, see `crate::relais`) then
//! drives it: space kept for listings, sources, ports, state, log,
//! update and uninstallation. There is no web interface on the
//! server: everything goes through the application.
//!
//! A Docker container (NAS, home server) has neither SSH nor systemd: it is
//! reached "directly" (`Kind::Direct`), on the local network only,
//! with the container's token (see `crate::direct`).
//!
//! The user can register several connections (Linux server, Docker,
//! NAS), each with a free name; they drive one at a time. Addresses and
//! identifiers are in `serveurs.json`; passwords, keys, passphrases
//! and tokens stay in the system keychain (one set per
//! connection, `serveur:<id>:…`), never in a file or in the log.

pub mod account;
pub mod alerts;
pub mod api;
mod direct;
mod distant;
mod find;
mod key;
mod ssh;
mod tunnel;

use serde::{Deserialize, Serialize};
use veldra_core::keychain::Keychain;
use veldra_core::secrets::SecretStore;

/// Old file: a single server (taken over as the first connection).
const OLD_FILE: &str = "serveur.json";
/// All registered connections, and the one being driven.
const FILE: &str = "serveurs.json";
/// Maximum number of registered connections.
const MAX_CONNECTIONS: usize = 32;
/// Maximum length of a connection's free name.
const MAX_NAME: usize = 40;

/// Names of the secrets in the keychain (prefixed by the connection id).
const PASSWORD: &str = "password";
const KEY: &str = "key";
const PASSPHRASE: &str = "passphrase";
const TOKEN: &str = "jeton";

/// Way to reach the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Debian/Ubuntu server driven by SSH (relay installed by the application).
    #[default]
    Ssh,
    /// Docker container: container API on the local network, with token.
    Direct,
}

/// Type chosen by the user, shown in the list.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Type {
    #[default]
    Linux,
    Docker,
    Nas,
}

impl Type {
    pub fn kind(self) -> Kind {
        match self {
            Type::Linux => Kind::Ssh,
            Type::Docker | Type::Nas => Kind::Direct,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    Password,
    Key,
}

/// A registered connection (without secrets).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Internal identifier ("c1", "c2"…), also used to name the secrets.
    #[serde(default)]
    pub id: String,
    /// Free name chosen by the user.
    #[serde(default)]
    pub name: String,
    #[serde(default, rename = "type")]
    pub kind_choice: Type,
    #[serde(default)]
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: Auth,
    /// Fingerprint of the server key, retained at the first connection.
    #[serde(default)]
    pub fingerprint: String,
    /// The relay was installed by the application.
    #[serde(default)]
    pub installed: bool,
    /// Last successful connection (Unix seconds).
    #[serde(default)]
    pub last_ok: Option<u64>,
}

/// Content of `serveurs.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub connections: Vec<Config>,
}

/// Secrets read from the keychain for a connection.
#[derive(Default)]
pub struct Secrets {
    pub password: String,
    pub key: String,
    pub passphrase: Option<String>,
}

impl Drop for Secrets {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.password.zeroize();
        self.key.zeroize();
        if let Some(p) = self.passphrase.as_mut() {
            p.zeroize();
        }
    }
}

/// Avoids two crossed writes of `serveurs.json` (API and tasks).
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

/// Name of a secret of connection `id` in the keychain.
fn secret(id: &str, what: &str) -> String {
    format!("serveur:{id}:{what}")
}

/// All the connections. Takes over the old `serveur.json` the first time.
pub fn list() -> Saved {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read_or_migrate()
}

fn read_or_migrate() -> Saved {
    if let Ok(raw) = std::fs::read(path()) {
        return serde_json::from_slice(&raw).unwrap_or_default();
    }
    let old_path = veldra_core::paths::data_dir().join(OLD_FILE);
    let Some(mut old) = std::fs::read(&old_path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Config>(&raw).ok())
    else {
        return Saved::default();
    };
    old.id = "c1".into();
    old.name = old.host.clone();
    old.kind_choice = match old.kind {
        Kind::Ssh => Type::Linux,
        Kind::Direct => Type::Nas,
    };
    // Secrets of the old server: copied under the connection's name.
    // The old file and its secrets stay as long as the connection exists,
    // so that a previous version of the application still works.
    for what in [PASSWORD, KEY, PASSPHRASE, TOKEN] {
        if let Ok(Some(value)) = Keychain.get(&old_secret(what)) {
            let _ = Keychain.set(&secret(&old.id, what), &value);
        }
    }
    let saved = Saved {
        active: Some(old.id.clone()),
        connections: vec![old],
    };
    let _ = write(&saved);
    saved
}

fn old_secret(what: &str) -> String {
    format!("serveur:{what}")
}

/// Once deleted, the connection taken over from the old `serveur.json` also removes
/// this file and its secrets.
fn forget_old(config: &Config) {
    let old_path = veldra_core::paths::data_dir().join(OLD_FILE);
    let Some(old) = std::fs::read(&old_path)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Config>(&raw).ok())
    else {
        return;
    };
    if (old.kind, old.host.as_str(), old.port) == (config.kind, config.host.as_str(), config.port) {
        let _ = std::fs::remove_file(old_path);
        for what in [PASSWORD, KEY, PASSPHRASE, TOKEN] {
            let _ = Keychain.delete(&old_secret(what));
        }
    }
}

fn write(saved: &Saved) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(saved).map_err(|e| e.to_string())?;
    veldra_core::fsutil::write_private(&path(), &raw)
        .map_err(|_| "Impossible d'enregistrer le serveur.".to_owned())
}

/// Connection driven right now.
pub fn load() -> Option<Config> {
    let saved = list();
    let active = saved.active?;
    saved.connections.into_iter().find(|c| c.id == active)
}

/// Retains the fingerprint and installation of a registered connection (the
/// rest, which the user may have modified in the meantime, is not touched).
pub fn store(config: &Config) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    match saved.connections.iter_mut().find(|c| c.id == config.id) {
        Some(slot) => {
            slot.fingerprint.clone_from(&config.fingerprint);
            slot.installed = config.installed;
        }
        // Connection deleted in the meantime: nothing to keep.
        None => return Ok(()),
    }
    write(&saved)
}

/// Chooses the driven connection (`None`: none anymore).
pub fn set_active(id: Option<&str>) -> Result<(), String> {
    // The web page tunnel leads to the old connection.
    tunnel::close();
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    if let Some(id) = id {
        if !saved.connections.iter().any(|c| c.id == id) {
            return Err("Connexion inconnue.".into());
        }
    }
    saved.active = id.map(str::to_owned);
    write(&saved)
}

/// Retains the date of the last successful connection.
pub fn mark_ok(id: &str) {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    if let Some(c) = saved.connections.iter_mut().find(|c| c.id == id) {
        c.last_ok = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|d| d.as_secs());
        let _ = write(&saved);
    }
}

/// Host name, IPv4 or IPv6: nothing that looks like an option or a path.
pub fn clean_host(raw: &str) -> Result<String, String> {
    let host = raw.trim().trim_start_matches('[').trim_end_matches(']');
    let ok = !host.is_empty()
        && host.len() <= 253
        && !host.starts_with('-')
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '_'));
    if ok {
        Ok(host.to_owned())
    } else {
        Err("Adresse du serveur invalide (une IP ou un nom, sans « ssh:// » ni port).".into())
    }
}

pub fn clean_username(raw: &str) -> Result<String, String> {
    let name = raw.trim();
    let ok = !name.is_empty()
        && name.len() <= 32
        && !name.starts_with('-')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if ok {
        Ok(name.to_owned())
    } else {
        Err("Identifiant invalide.".into())
    }
}

/// Free name: plain text, no control character, 40 characters at most.
pub fn clean_name(raw: &str, host: &str) -> String {
    let name: String = raw
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect();
    if name.trim().is_empty() {
        host.to_owned()
    } else {
        name.trim().to_owned()
    }
}

/// What the user sends on registration. An absent or empty secret
/// keeps the one already saved.
pub struct NewSecrets {
    pub token: Option<String>,
    pub password: Option<String>,
    pub key: Option<String>,
    pub passphrase: Option<String>,
}

/// Adds (`config.id` empty) or edits a connection. Does not connect to it.
pub fn save(mut config: Config, secrets: NewSecrets) -> Result<Config, String> {
    if let Some(key) = &secrets.key {
        if !key.is_empty() && !key.contains("PRIVATE KEY") {
            return Err("Collez la clé privée complète (bloc « BEGIN … PRIVATE KEY »).".into());
        }
    }
    if let Some(token) = &secrets.token {
        if !token.is_empty() && !crate::direct::valid_token(token) {
            return Err("Jeton invalide : copiez-le en entier (veldrad jeton).".into());
        }
    }
    // Secrets or server possibly changed: the web page tunnel will
    // reopen on demand with the new ones.
    tunnel::close();
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    let old = saved
        .connections
        .iter()
        .find(|c| !config.id.is_empty() && c.id == config.id)
        .cloned();
    match &old {
        Some(old) => {
            // Same machine: we keep the retained fingerprint and the installation.
            if (old.kind, old.host.as_str(), old.port)
                == (config.kind, config.host.as_str(), config.port)
            {
                config.fingerprint.clone_from(&old.fingerprint);
                config.installed =
                    config.installed || (old.installed && old.username == config.username);
            }
            config.last_ok = old.last_ok;
        }
        None => {
            if !config.id.is_empty() {
                return Err("Connexion inconnue.".into());
            }
            if saved.connections.len() >= MAX_CONNECTIONS {
                return Err("Trop de connexions enregistrées.".into());
            }
            let mut n = saved.connections.len() + 1;
            while saved.connections.iter().any(|c| c.id == format!("c{n}")) {
                n += 1;
            }
            config.id = format!("c{n}");
            config.last_ok = None;
        }
    }
    let id = config.id.clone();
    let set = |what: &str, value: Option<String>| -> Result<(), String> {
        match value.filter(|v| !v.is_empty()) {
            Some(v) => Keychain
                .set(&secret(&id, what), &v)
                .map_err(|e| e.to_string()),
            None => Ok(()),
        }
    };
    set(TOKEN, secrets.token)?;
    set(PASSWORD, secrets.password)?;
    set(KEY, secrets.key)?;
    if secrets.passphrase.is_some() {
        // Empty passphrase sent on purpose: the key has none.
        let _ = Keychain.delete(&secret(&id, PASSPHRASE));
        set(PASSPHRASE, secrets.passphrase)?;
    }
    match saved.connections.iter_mut().find(|c| c.id == id) {
        Some(slot) => *slot = config.clone(),
        None => saved.connections.push(config.clone()),
    }
    write(&saved)?;
    Ok(config)
}

/// Deletes a connection and its secrets (the installed relay stays).
pub fn delete(id: &str) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    let Some(gone) = saved.connections.iter().find(|c| c.id == id).cloned() else {
        return Err("Connexion inconnue.".into());
    };
    saved.connections.retain(|c| c.id != id);
    forget_old(&gone);
    tunnel::close();
    if saved.active.as_deref() == Some(id) {
        saved.active = None;
    }
    for what in [PASSWORD, KEY, PASSPHRASE, TOKEN] {
        Keychain
            .delete(&secret(id, what))
            .map_err(|e| e.to_string())?;
    }
    write(&saved)
}

pub fn has_secret(config: &Config) -> bool {
    let what = match (config.kind, config.auth) {
        (Kind::Direct, _) => TOKEN,
        (Kind::Ssh, Auth::Password) => PASSWORD,
        (Kind::Ssh, Auth::Key) => KEY,
    };
    matches!(Keychain.get(&secret(&config.id, what)), Ok(Some(v)) if !v.is_empty())
}

/// Reads the secrets (blocking call: never from an async task).
fn secrets(config: &Config) -> Result<Secrets, String> {
    let get = |what: &str| {
        Keychain
            .get(&secret(&config.id, what))
            .map_err(|e| e.to_string())
    };
    let s = Secrets {
        password: get(PASSWORD)?.unwrap_or_default(),
        key: get(KEY)?.unwrap_or_default(),
        passphrase: get(PASSPHRASE)?.filter(|p| !p.is_empty()),
    };
    let missing = match config.auth {
        Auth::Password => s.password.is_empty(),
        Auth::Key => s.key.is_empty(),
    };
    if missing {
        return Err("Mot de passe ou clé SSH manquant : enregistrez-le d'abord.".into());
    }
    Ok(s)
}

/// Token of the driven connection's container (blocking call).
fn token(config: &Config) -> Result<String, String> {
    Keychain
        .get(&secret(&config.id, TOKEN))
        .map_err(|e| e.to_string())?
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "Jeton du conteneur manquant : enregistrez-le d'abord.".into())
}

/// Retains the fingerprint seen at the first connection.
fn remember_fingerprint(config: &mut Config, seen: &str) {
    if config.fingerprint.is_empty() && !seen.is_empty() {
        config.fingerprint = seen.to_owned();
        let _ = store(config);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_are_checked() {
        assert_eq!(clean_host(" 192.168.1.10 ").unwrap(), "192.168.1.10");
        assert_eq!(clean_host("[2001:db8::1]").unwrap(), "2001:db8::1");
        assert_eq!(
            clean_host("relais.example.org").unwrap(),
            "relais.example.org"
        );
        assert!(clean_host("ssh://x").is_err());
        assert!(clean_host("-oProxyCommand=x").is_err());
        assert!(clean_host("a b").is_err());
    }

    #[test]
    fn names_are_cleaned() {
        assert_eq!(
            clean_name("  NAS du salon ", "192.168.1.20"),
            "NAS du salon"
        );
        assert_eq!(clean_name("", "192.168.1.20"), "192.168.1.20");
        assert_eq!(clean_name("a\u{7}b", "h"), "ab");
        assert_eq!(clean_name(&"x".repeat(80), "h").chars().count(), MAX_NAME);
    }

    #[test]
    fn types_choose_the_way_in() {
        assert_eq!(Type::Linux.kind(), Kind::Ssh);
        assert_eq!(Type::Docker.kind(), Kind::Direct);
        assert_eq!(Type::Nas.kind(), Kind::Direct);
        let old: Config = serde_json::from_str(
            r#"{"kind":"direct","host":"h","port":47820,"username":"","auth":"password"}"#,
        )
        .unwrap();
        assert!(old.id.is_empty() && old.last_ok.is_none());
    }

    #[test]
    fn usernames_are_checked() {
        assert_eq!(clean_username("damien").unwrap(), "damien");
        assert!(clean_username("root;rm").is_err());
        assert!(clean_username("").is_err());
    }
}
