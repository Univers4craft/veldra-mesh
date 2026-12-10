//! Secrets kept by the system keychain (Gnome Keyring / KWallet on
//! Linux, Credential Manager on Windows), never in a Veldra
//! file: personal API keys and the remembered session.
//!
//! The keychain itself is plugged in by the graphical client; this module only
//! knows the `SecretStore` interface, which makes it testable.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::Mutex;

use crate::fsutil;
use crate::profile::{ProfileStore, Session};

#[derive(Debug, thiserror::Error)]
#[error("Trousseau du système indisponible : {0}")]
pub struct SecretError(pub String);

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError>;
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError>;
    fn delete(&self, key: &str) -> Result<(), SecretError>;
}

/// API keys that each user enters themselves (none is provided
/// with the software, which is open source).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKey {
    Tmdb,
    AcoustId,
    IgdbClientId,
    IgdbClientSecret,
    /// Optional: Google Books also answers without a key, with a
    /// tighter quota.
    GoogleBooks,
    /// Optional: viewer subtitles.
    OpenSubtitles,
}

impl ApiKey {
    pub const ALL: [ApiKey; 6] = [
        Self::Tmdb,
        Self::AcoustId,
        Self::IgdbClientId,
        Self::IgdbClientSecret,
        Self::GoogleBooks,
        Self::OpenSubtitles,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Tmdb => "tmdb",
            Self::AcoustId => "acoustid",
            Self::IgdbClientId => "igdb_client_id",
            Self::IgdbClientSecret => "igdb_client_secret",
            Self::GoogleBooks => "google_books",
            Self::OpenSubtitles => "opensubtitles",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    pub(crate) fn entry(self) -> String {
        format!("api:{}", self.id())
    }

    pub fn get(self, store: &dyn SecretStore) -> Result<Option<String>, SecretError> {
        store.get(&self.entry())
    }

    /// An empty value clears the key.
    pub fn set(self, store: &dyn SecretStore, value: &str) -> Result<(), SecretError> {
        let value = value.trim();
        if value.is_empty() {
            store.delete(&self.entry())
        } else {
            store.set(&self.entry(), value)
        }
    }
}

/// "Remember me": the private key goes into the keychain, and a small
/// file only indicates which account to reopen (its public key).
pub struct Remembered {
    file: PathBuf,
}

impl Remembered {
    pub fn new(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    pub fn remember(&self, session: &Session, store: &dyn SecretStore) -> Result<(), SecretError> {
        self.remember_key(&session.identity.public_key_hex(), &session.secret(), store)
    }

    /// Variant without `Session`, to call it from another thread.
    pub fn remember_key(
        &self,
        public_key: &str,
        secret: &[u8; 32],
        store: &dyn SecretStore,
    ) -> Result<(), SecretError> {
        store.set(&entry(public_key), &hex::encode(secret))?;
        fsutil::write_private(&self.file, public_key.as_bytes())
            .map_err(|e| SecretError(e.to_string()))
    }

    pub fn forget(&self, store: &dyn SecretStore) -> Result<(), SecretError> {
        if let Some(public_key) = self.public_key() {
            store.delete(&entry(&public_key))?;
        }
        match fs::remove_file(&self.file) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(SecretError(e.to_string())),
            _ => Ok(()),
        }
    }

    /// Reopens the remembered session; forgets it if it is no longer valid.
    pub fn restore(&self, profiles: &ProfileStore, store: &dyn SecretStore) -> Option<Session> {
        let public_key = self.public_key()?;
        let secret = store
            .get(&entry(&public_key))
            .ok()
            .flatten()
            .and_then(|h| hex::decode(h).ok())
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
            .map(zeroize::Zeroizing::new);
        let session = secret.and_then(|s| profiles.resume(&public_key, &s).ok());
        if session.is_none() {
            let _ = self.forget(store);
        }
        session
    }

    pub fn is_set(&self) -> bool {
        self.public_key().is_some()
    }

    fn public_key(&self) -> Option<String> {
        let raw = fs::read_to_string(&self.file).ok()?;
        let key = raw.trim();
        (key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit())).then(|| key.to_owned())
    }
}

fn entry(public_key: &str) -> String {
    format!("session:{public_key}")
}

/// In-memory keychain, for tests and when the system has none.
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self
            .0
            .lock()
            .map_err(|e| SecretError(e.to_string()))?
            .get(key)
            .cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        self.0
            .lock()
            .map_err(|e| SecretError(e.to_string()))?
            .insert(key.into(), value.into());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.0
            .lock()
            .map_err(|e| SecretError(e.to_string()))?
            .remove(key);
        Ok(())
    }
}
