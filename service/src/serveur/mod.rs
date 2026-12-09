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
//! L'utilisateur peut enregistrer plusieurs connexions (serveur Linux, Docker,
//! NAS), chacune avec un nom libre ; il en pilote une à la fois. Adresses et
//! identifiants sont dans `serveurs.json` ; mots de passe, clés, phrases de
//! passe et jetons restent dans le trousseau du système (un jeu par
//! connexion, `serveur:<id>:…`), jamais dans un fichier ni dans le journal.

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

/// Ancien fichier : un seul serveur (repris comme première connexion).
const OLD_FILE: &str = "serveur.json";
/// Toutes les connexions enregistrées, et celle qu'on pilote.
const FILE: &str = "serveurs.json";
/// Nombre maximal de connexions enregistrées.
const MAX_CONNECTIONS: usize = 32;
/// Longueur maximale du nom libre d'une connexion.
const MAX_NAME: usize = 40;

/// Noms des secrets dans le trousseau (préfixés par l'id de la connexion).
const PASSWORD: &str = "password";
const KEY: &str = "key";
const PASSPHRASE: &str = "passphrase";
const TOKEN: &str = "jeton";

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

/// Type choisi par l'utilisateur, affiché dans la liste.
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

/// Une connexion enregistrée (sans secret).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Config {
    /// Identifiant interne (« c1 », « c2 »…), sert aussi à nommer les secrets.
    #[serde(default)]
    pub id: String,
    /// Nom libre choisi par l'utilisateur.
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
    /// Empreinte de la clé du serveur, retenue à la première connexion.
    #[serde(default)]
    pub fingerprint: String,
    /// Le relais a été installé par l'application.
    #[serde(default)]
    pub installed: bool,
    /// Dernière connexion réussie (secondes Unix).
    #[serde(default)]
    pub last_ok: Option<u64>,
}

/// Contenu de `serveurs.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    #[serde(default)]
    pub active: Option<String>,
    #[serde(default)]
    pub connections: Vec<Config>,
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

/// Évite deux écritures croisées de `serveurs.json` (API et tâches).
static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

/// Nom d'un secret de la connexion `id` dans le trousseau.
fn secret(id: &str, what: &str) -> String {
    format!("serveur:{id}:{what}")
}

/// Toutes les connexions. Reprend l'ancien `serveur.json` la première fois.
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
    // Secrets de l'ancien serveur : recopiés sous le nom de la connexion.
    // L'ancien fichier et ses secrets restent tant que la connexion existe,
    // pour qu'une version précédente de l'application marche encore.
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

/// Supprimée, la connexion reprise de l'ancien `serveur.json` emporte aussi
/// ce fichier et ses secrets.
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

/// Connexion pilotée en ce moment.
pub fn load() -> Option<Config> {
    let saved = list();
    let active = saved.active?;
    saved.connections.into_iter().find(|c| c.id == active)
}

/// Retient l'empreinte et l'installation d'une connexion enregistrée (le
/// reste, que l'utilisateur a pu modifier entre-temps, n'est pas touché).
pub fn store(config: &Config) -> Result<(), String> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut saved = read_or_migrate();
    match saved.connections.iter_mut().find(|c| c.id == config.id) {
        Some(slot) => {
            slot.fingerprint.clone_from(&config.fingerprint);
            slot.installed = config.installed;
        }
        // Connexion supprimée entre-temps : rien à garder.
        None => return Ok(()),
    }
    write(&saved)
}

/// Choisit la connexion pilotée (`None` : plus aucune).
pub fn set_active(id: Option<&str>) -> Result<(), String> {
    // Le tunnel de la page web mène à l'ancienne connexion.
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

/// Retient la date de la dernière connexion réussie.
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

/// Nom libre : texte simple, sans caractère de contrôle, 40 caractères au plus.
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

/// Ce que l'utilisateur envoie à l'enregistrement. Un secret absent ou vide
/// garde celui déjà enregistré.
pub struct NewSecrets {
    pub token: Option<String>,
    pub password: Option<String>,
    pub key: Option<String>,
    pub passphrase: Option<String>,
}

/// Ajoute (`config.id` vide) ou modifie une connexion. Ne s'y connecte pas.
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
    // Secrets ou serveur peut-être changés : le tunnel de la page web se
    // rouvrira à la demande avec les nouveaux.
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
            // Même machine : on garde l'empreinte retenue et l'installation.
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
        // Phrase vide envoyée exprès : la clé n'en a pas.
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

/// Supprime une connexion et ses secrets (le relais installé reste).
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

/// Lit les secrets (appel bloquant : jamais depuis une tâche asynchrone).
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

/// Jeton du conteneur de la connexion pilotée (appel bloquant).
fn token(config: &Config) -> Result<String, String> {
    Keychain
        .get(&secret(&config.id, TOKEN))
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
