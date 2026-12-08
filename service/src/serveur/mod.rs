//! Réglages › Serveur : le serveur relais de l'utilisateur.
//!
//! L'utilisateur donne l'adresse, le port, l'identifiant et un mot de passe
//! ou une clé SSH. Le service s'y connecte en SSH, y installe un relais
//! Veldra Mesh (ce même service, sans fenêtre, voir `crate::relais`) puis le
//! pilote : place gardée pour les fiches, sources, ports, état, journal,
//! mise à jour et désinstallation. Il n'y a aucune interface web sur le
//! serveur : tout passe par l'application.
//!
//! Un conteneur Docker (NAS, serveur maison) n'a ni SSH ni systemd : on s'y
//! connecte « en direct » (`Kind::Direct`), sur le réseau local seulement,
//! avec le jeton du conteneur (voir `crate::direct`).
//!
//! L'adresse et l'identifiant sont dans `serveur.json` ; le mot de passe, la
//! clé, sa phrase de passe et le jeton du conteneur restent dans le trousseau
//! du système, jamais dans un fichier ni dans le journal.

pub mod alertes;
pub mod api;
mod cle;
pub mod compte;
mod direct;
mod distant;
mod ssh;
mod trouver;
mod tunnel;

use serde::{Deserialize, Serialize};
use veldra_core::keychain::Keychain;
use veldra_core::secrets::SecretStore;

const FILE: &str = "serveur.json";
const SECRET_PASSWORD: &str = "serveur:password";
const SECRET_KEY: &str = "serveur:key";
const SECRET_PASSPHRASE: &str = "serveur:passphrase";
const SECRET_TOKEN: &str = "serveur:jeton";

/// Façon de joindre le serveur.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Serveur Debian/Ubuntu piloté par SSH (relais installé par l'application).
    #[default]
    Ssh,
    /// Conteneur Docker : API du conteneur sur le réseau local, avec jeton.
    Direct,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Auth {
    Password,
    Key,
}

/// Réglage enregistré (sans secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub kind: Kind,
    pub host: String,
    pub port: u16,
    pub username: String,
    pub auth: Auth,
    /// Empreinte de la clé du serveur, retenue à la première connexion.
    #[serde(default)]
    pub fingerprint: String,
    /// Le relais a été installé par l'application.
    #[serde(default)]
    pub installed: bool,
}

/// Secrets lus dans le trousseau pour une connexion.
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

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

pub fn load() -> Option<Config> {
    let raw = std::fs::read(path()).ok()?;
    serde_json::from_slice(&raw).ok()
}

pub fn store(config: &Config) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(config).map_err(|e| e.to_string())?;
    veldra_core::fsutil::write_private(&path(), &raw)
        .map_err(|_| "Impossible d'enregistrer le serveur.".to_owned())
}

/// Nom d'hôte, IPv4 ou IPv6 : rien qui ressemble à une option ou à un chemin.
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

/// Ce que l'utilisateur envoie à l'enregistrement. Un secret absent ou vide
/// garde celui déjà enregistré.
pub struct NewSecrets {
    pub token: Option<String>,
    pub password: Option<String>,
    pub key: Option<String>,
    pub passphrase: Option<String>,
}

pub fn save(mut config: Config, secrets: NewSecrets) -> Result<Config, String> {
    let old = load();
    // Secrets ou serveur peut-être changés : le tunnel de la page web se
    // rouvrira à la demande avec les nouveaux.
    tunnel::close();
    // Autre serveur : on oublie l'empreinte retenue et l'installation.
    if let Some(old) = &old {
        if (old.kind, old.host.as_str(), old.port)
            == (config.kind, config.host.as_str(), config.port)
        {
            config.fingerprint.clone_from(&old.fingerprint);
            config.installed = old.installed && old.username == config.username;
        }
    }
    let set = |name: &str, value: Option<String>| -> Result<(), String> {
        match value.filter(|v| !v.is_empty()) {
            Some(v) => Keychain.set(name, &v).map_err(|e| e.to_string()),
            None => Ok(()),
        }
    };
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
    set(SECRET_TOKEN, secrets.token)?;
    set(SECRET_PASSWORD, secrets.password)?;
    set(SECRET_KEY, secrets.key)?;
    if secrets.passphrase.is_some() {
        // Phrase vide envoyée exprès : la clé n'en a pas.
        let _ = Keychain.delete(SECRET_PASSPHRASE);
        set(SECRET_PASSPHRASE, secrets.passphrase)?;
    }
    store(&config)?;
    Ok(config)
}

pub fn forget() -> Result<(), String> {
    tunnel::close();
    let _ = std::fs::remove_file(path());
    for name in [SECRET_PASSWORD, SECRET_KEY, SECRET_PASSPHRASE, SECRET_TOKEN] {
        Keychain.delete(name).map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn has_secret(config: &Config) -> bool {
    let name = match (config.kind, config.auth) {
        (Kind::Direct, _) => SECRET_TOKEN,
        (Kind::Ssh, Auth::Password) => SECRET_PASSWORD,
        (Kind::Ssh, Auth::Key) => SECRET_KEY,
    };
    matches!(Keychain.get(name), Ok(Some(v)) if !v.is_empty())
}

/// Lit les secrets (appel bloquant : jamais depuis une tâche asynchrone).
fn secrets(config: &Config) -> Result<Secrets, String> {
    let get = |name: &str| Keychain.get(name).map_err(|e| e.to_string());
    let s = Secrets {
        password: get(SECRET_PASSWORD)?.unwrap_or_default(),
        key: get(SECRET_KEY)?.unwrap_or_default(),
        passphrase: get(SECRET_PASSPHRASE)?.filter(|p| !p.is_empty()),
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

/// Jeton du conteneur (appel bloquant).
fn token() -> Result<String, String> {
    Keychain
        .get(SECRET_TOKEN)
        .map_err(|e| e.to_string())?
        .filter(|t| !t.is_empty())
        .ok_or_else(|| "Jeton du conteneur manquant : enregistrez-le d'abord.".into())
}

/// Retient l'empreinte vue à la première connexion.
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
    fn usernames_are_checked() {
        assert_eq!(clean_username("damien").unwrap(), "damien");
        assert!(clean_username("root;rm").is_err());
        assert!(clean_username("").is_err());
    }
}
