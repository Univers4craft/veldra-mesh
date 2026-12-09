//! Sauvegarde du profil (Réglages > Compte), pour passer sur un autre PC.
//!
//! Un seul fichier `.veldra` contient le compte (la clé privée, déjà chiffrée
//! par le mot de passe du compte), les réglages et sources, les secrets du
//! trousseau (clés d'API, mot de passe de la seedbox) et les préférences
//! d'affichage. Le tout est chiffré une seconde fois par le mot de passe de
//! la sauvegarde : Argon2id puis XChaCha20-Poly1305, comme le profil.

use std::collections::BTreeMap;
use std::path::Path;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::account::ExportedProfile;
use crate::interface::InterfacePrefs;
use crate::secrets::ApiKey;
use crate::settings::Settings;
use crate::vault::{derive_key, KdfParams};

pub const FORMAT: &str = "veldra-mesh-sauvegarde";
pub const VERSION: u32 = 1;
pub const EXTENSION: &str = "veldra";
/// Un fond d'écran perso peut être gardé dans les préférences d'affichage.
pub const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Entrée du trousseau du mot de passe de la seedbox (voir le service).
pub const SEEDBOX_SECRET: &str = "seedbox:password";
/// Préférences d'affichage de l'interface gardées (localStorage).
const DISPLAY_PREFIXES: [&str; 3] = ["veldra.", "home.", "boutique."];
const MAX_DISPLAY_ENTRIES: usize = 500;

#[derive(Debug, thiserror::Error)]
pub enum BackupError {
    #[error("Mot de passe de la sauvegarde incorrect, ou fichier abîmé.")]
    Decrypt,
    #[error("Ce fichier n'est pas une sauvegarde de Veldra Mesh.")]
    NotABackup,
    #[error(
        "Cette sauvegarde vient d'une version plus récente de Veldra Mesh : mettez-le à jour."
    )]
    TooNew,
    #[error(
        "Le mot de passe de la sauvegarde doit contenir au moins {} caractères.",
        crate::profile::MIN_PASSWORD_LEN
    )]
    WeakPassword,
    #[error("Fichier de sauvegarde trop gros.")]
    TooBig,
    #[error("Impossible de lire ou d'écrire le fichier de sauvegarde.")]
    Io(#[from] std::io::Error),
}

/// Ce que la sauvegarde contient, une fois déchiffrée.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    pub created_at: u64,
    pub profile: Option<ExportedProfile>,
    pub settings: Option<Settings>,
    pub interface: Option<InterfacePrefs>,
    /// Configuration de la seedbox (`seedbox.json`), sans son mot de passe.
    pub seedbox: Option<serde_json::Value>,
    /// Entrées du trousseau, limitées à [`secret_entries`].
    pub secrets: BTreeMap<String, String>,
    /// Préférences d'affichage de l'interface.
    pub display: BTreeMap<String, String>,
}

impl Contents {
    /// Retire ce qui n'a rien à faire dans une sauvegarde (fichier modifié
    /// à la main) : secrets inconnus, préférences hors de l'interface.
    pub fn sanitized(mut self) -> Self {
        let allowed = secret_entries();
        self.secrets
            .retain(|k, v| allowed.contains(k) && !v.trim().is_empty() && v.len() <= 4096);
        self.display.retain(|k, _| is_display_key(k));
        while self.display.len() > MAX_DISPLAY_ENTRIES {
            self.display.pop_last();
        }
        self.settings = self.settings.map(Settings::sanitized);
        self.interface = self.interface.map(InterfacePrefs::sanitized);
        self.seedbox = self.seedbox.filter(serde_json::Value::is_object);
        self
    }
}

/// Entrées du trousseau qu'une sauvegarde peut emporter. Jamais la clé de
/// créateur ni la session mémorisée.
pub fn secret_entries() -> Vec<String> {
    let mut out: Vec<String> = ApiKey::ALL.iter().map(|k| k.entry()).collect();
    out.push(SEEDBOX_SECRET.into());
    out
}

pub fn is_display_key(key: &str) -> bool {
    key.len() <= 120 && DISPLAY_PREFIXES.iter().any(|p| key.starts_with(p))
}

#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    kdf: KdfParams,
    salt: String,
    nonce: String,
    data: String,
}

fn associated(version: u32) -> Vec<u8> {
    format!("{FORMAT}-v{version}").into_bytes()
}

pub fn check_password(password: &str) -> Result<(), BackupError> {
    crate::profile::check_password(password).map_err(|_| BackupError::WeakPassword)
}

/// Chiffre la sauvegarde ; renvoie le contenu du fichier `.veldra`.
pub fn seal(contents: &Contents, password: &str, kdf: KdfParams) -> Result<Vec<u8>, BackupError> {
    check_password(password)?;
    let plain = Zeroizing::new(serde_json::to_vec(contents).map_err(std::io::Error::other)?);
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);
    let key = derive_key(password, &salt, kdf).map_err(|_| BackupError::Decrypt)?;
    let data = XChaCha20Poly1305::new(key.as_ref().into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &plain,
                aad: &associated(VERSION),
            },
        )
        .map_err(|_| BackupError::Decrypt)?;
    let envelope = Envelope {
        format: FORMAT.into(),
        version: VERSION,
        kdf,
        salt: hex::encode(salt),
        nonce: hex::encode(nonce),
        data: B64.encode(data),
    };
    Ok(serde_json::to_vec_pretty(&envelope).map_err(std::io::Error::other)?)
}

/// Déchiffre un fichier `.veldra`.
pub fn open(raw: &[u8], password: &str) -> Result<Contents, BackupError> {
    if raw.len() as u64 > MAX_FILE_BYTES {
        return Err(BackupError::TooBig);
    }
    let envelope: Envelope = serde_json::from_slice(raw).map_err(|_| BackupError::NotABackup)?;
    if envelope.format != FORMAT {
        return Err(BackupError::NotABackup);
    }
    if envelope.version > VERSION {
        return Err(BackupError::TooNew);
    }
    let salt = hex::decode(&envelope.salt).map_err(|_| BackupError::NotABackup)?;
    let nonce = hex::decode(&envelope.nonce).map_err(|_| BackupError::NotABackup)?;
    let data = B64
        .decode(&envelope.data)
        .map_err(|_| BackupError::NotABackup)?;
    if nonce.len() != 24 || salt.len() < 8 {
        return Err(BackupError::NotABackup);
    }
    // Les plafonds d'Argon2id sont vérifiés avant tout calcul.
    let key = derive_key(password, &salt, envelope.kdf).map_err(|_| BackupError::NotABackup)?;
    let plain = Zeroizing::new(
        XChaCha20Poly1305::new(key.as_ref().into())
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &data,
                    aad: &associated(envelope.version),
                },
            )
            .map_err(|_| BackupError::Decrypt)?,
    );
    let contents: Contents = serde_json::from_slice(&plain).map_err(|_| BackupError::NotABackup)?;
    Ok(contents.sanitized())
}

pub fn read(path: &Path, password: &str) -> Result<Contents, BackupError> {
    if std::fs::metadata(path)?.len() > MAX_FILE_BYTES {
        return Err(BackupError::TooBig);
    }
    open(&std::fs::read(path)?, password)
}

/// Adapte les réglages d'un autre PC à celui-ci : les chemins qui n'existent
/// pas ici (dossier des téléchargements, dossiers partagés, sources
/// « dossier ») sont remplacés par ceux de ce PC ou laissés de côté.
pub fn adapt_settings(mut imported: Settings, current: &Settings) -> Settings {
    if !imported.download_dir.is_dir() {
        imported.download_dir = current.download_dir.clone();
    }
    let mut shares: Vec<_> = imported
        .shares
        .into_iter()
        .filter(|s| s.path.exists())
        .collect();
    for mine in &current.shares {
        if !shares.iter().any(|s| s.path == mine.path) {
            shares.push(mine.clone());
        }
    }
    imported.shares = shares;
    imported
        .sources
        .custom
        .retain(|s| s.kind != "dossier" || Path::new(&s.value).is_dir());
    // Le réservé aux fiches dépend du disque : on garde celui de ce PC.
    imported.cache_limit_mb = current.cache_limit_mb;
    imported.sanitized()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };

    fn sample() -> Contents {
        let mut c = Contents {
            created_at: 42,
            settings: Some(Settings::default()),
            ..Contents::default()
        };
        c.secrets.insert("api:tmdb".into(), "cle-tmdb".into());
        c.display.insert("home.notes".into(), "mes notes".into());
        c
    }

    #[test]
    fn encrypted_then_decrypted() {
        let raw = seal(&sample(), "un long mot de passe", FAST).unwrap();
        let text = String::from_utf8_lossy(&raw);
        assert!(!text.contains("cle-tmdb") && !text.contains("mes notes"));
        let back = open(&raw, "un long mot de passe").unwrap();
        assert_eq!(back.created_at, 42);
        assert_eq!(back.secrets.get("api:tmdb").unwrap(), "cle-tmdb");
        assert_eq!(back.display.get("home.notes").unwrap(), "mes notes");
    }

    #[test]
    fn wrong_password_or_modified_file() {
        let raw = seal(&sample(), "un long mot de passe", FAST).unwrap();
        assert!(matches!(
            open(&raw, "un autre mot de passe"),
            Err(BackupError::Decrypt)
        ));
        let mut env: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        env["version"] = serde_json::json!(0);
        let raw = serde_json::to_vec(&env).unwrap();
        assert!(matches!(
            open(&raw, "un long mot de passe"),
            Err(BackupError::Decrypt)
        ));
        assert!(matches!(open(b"{}", "x"), Err(BackupError::NotABackup)));
    }

    #[test]
    fn too_short_password_is_refused() {
        assert!(matches!(
            seal(&sample(), "court", FAST),
            Err(BackupError::WeakPassword)
        ));
    }

    #[test]
    fn future_version_refused() {
        let raw = seal(&sample(), "un long mot de passe", FAST).unwrap();
        let mut env: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        env["version"] = serde_json::json!(VERSION + 1);
        let raw = serde_json::to_vec(&env).unwrap();
        assert!(matches!(
            open(&raw, "un long mot de passe"),
            Err(BackupError::TooNew)
        ));
    }

    #[test]
    fn unknown_secrets_and_preferences_removed() {
        let mut c = sample();
        c.secrets.insert("createur:cle".into(), "x".into());
        c.secrets.insert("session:abc".into(), "x".into());
        c.display.insert("autre".into(), "x".into());
        let c = c.sanitized();
        assert_eq!(c.secrets.keys().collect::<Vec<_>>(), ["api:tmdb"]);
        assert_eq!(c.display.keys().collect::<Vec<_>>(), ["home.notes"]);
    }

    #[test]
    fn settings_adapted_to_this_pc() {
        let here = tempfile::tempdir().unwrap();
        let mut current = Settings {
            download_dir: here.path().to_path_buf(),
            cache_limit_mb: 900,
            ..Settings::default()
        };
        let share = |path: &Path| -> crate::sources::SharedFolder {
            serde_json::from_value(serde_json::json!({ "path": path, "category": "film" })).unwrap()
        };
        current.shares.push(share(here.path()));
        let mut imported = Settings {
            download_dir: "/introuvable/veldra".into(),
            upload_limit_kib: 300,
            cache_limit_mb: 5000,
            ..Settings::default()
        };
        imported.shares.push(share(Path::new("/introuvable/films")));
        let out = adapt_settings(imported, &current);
        assert_eq!(out.download_dir, here.path());
        assert_eq!(out.upload_limit_kib, 300);
        assert_eq!(out.cache_limit_mb, 900);
        assert_eq!(out.shares.len(), 1);
        assert_eq!(out.shares[0].path, here.path());
    }
}
