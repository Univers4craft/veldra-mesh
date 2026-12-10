//! Backup of the server key (Settings › Server › Server key).
//!
//! The identity of a relay fits in a few small files of its
//! data folder (Iroh, share, import and messaging keys) and
//! its settings. The direct connection token is not part of it: it
//! is specific to each installation (the new container keeps its own). If the NAS disk fails,
//! putting them back on the new one is enough: other Veldra instances recognize it as
//! before, and its listings come back from the network.
//!
//! - `.veldra-serveur` file: encrypted by a password (Argon2id then
//!   XChaCha20-Poly1305, like the profile backup).
//! - Between the container and the app (direct connection, over HTTP on the
//!   local network), the keys travel encrypted with a key derived from the
//!   container token (HKDF), which only the two know. Over SSH, the channel
//!   is already encrypted.

use std::collections::BTreeMap;

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use zeroize::Zeroizing;

use crate::vault::{derive_key, KdfParams};

pub const FORMAT: &str = "veldra-mesh-cle-serveur";
pub const VERSION: u32 = 1;
pub const EXTENSION: &str = "veldra-serveur";
/// Files of the data folder that make up the identity of the server.
pub const FILES: [&str; 5] = [
    "iroh-key",
    "share-key",
    "import-key",
    "node-key",
    "settings.json",
];
const MAX_FILE: usize = 256 * 1024;
const AAD: &[u8] = b"veldra-mesh cle du serveur v1";

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum KeyError {
    #[error("Mot de passe incorrect ou fichier modifié.")]
    Decrypt,
    #[error("Ce fichier n'est pas une sauvegarde de clé de serveur Veldra Mesh.")]
    Format,
    #[error("Sauvegarde vide ou incomplète.")]
    Empty,
}

/// The identity files of a server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerKeys {
    pub created_at: u64,
    /// Name or address of the server, to tell it apart.
    #[serde(default)]
    pub host: String,
    /// Short fingerprint ("5A7B·91C2·E04F·3D18").
    #[serde(default)]
    pub fingerprint: String,
    /// File name → content in base64.
    pub files: BTreeMap<String, String>,
}

impl ServerKeys {
    /// Keeps only the allowed files, of reasonable size.
    pub fn checked(mut self) -> Result<Self, KeyError> {
        self.files.retain(|name, content| {
            FILES.contains(&name.as_str())
                && B64
                    .decode(content.as_bytes())
                    .is_ok_and(|b| !b.is_empty() && b.len() <= MAX_FILE)
        });
        if !self.files.keys().any(|n| n.ends_with("-key")) {
            return Err(KeyError::Empty);
        }
        self.host = self.host.chars().take(200).collect();
        self.fingerprint = self.fingerprint.chars().take(40).collect();
        Ok(self)
    }

    /// Content of a file.
    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        B64.decode(self.files.get(name)?.as_bytes()).ok()
    }
}

/// Readable fingerprint of a server: the first 8 bytes of the SHA-256 of its
/// keys, in 4 groups.
pub fn fingerprint(files: &BTreeMap<String, String>) -> String {
    use sha2::Digest;
    let mut h = Sha256::new();
    for (name, content) in files.iter().filter(|(n, _)| n.ends_with("-key")) {
        h.update(name.as_bytes());
        h.update(content.as_bytes());
    }
    let hex = hex::encode_upper(&h.finalize()[..8]);
    hex.as_bytes()
        .chunks(4)
        .map(|c| String::from_utf8_lossy(c).into_owned())
        .collect::<Vec<_>>()
        .join("·")
}

#[derive(Serialize, Deserialize)]
struct Sealed {
    format: String,
    version: u32,
    kdf: KdfParams,
    salt: String,
    nonce: String,
    data: String,
}

/// Encrypts the keys with a password: content of the `.veldra-serveur` file.
pub fn seal(keys: &ServerKeys, password: &str, kdf: KdfParams) -> Result<Vec<u8>, KeyError> {
    let mut salt = [0u8; 16];
    OsRng.fill_bytes(&mut salt);
    let key = derive_key(password, &salt, kdf).map_err(|_| KeyError::Format)?;
    let plain = Zeroizing::new(serde_json::to_vec(keys).map_err(|_| KeyError::Format)?);
    let (nonce, data) = encrypt(&key, &plain)?;
    serde_json::to_vec_pretty(&Sealed {
        format: FORMAT.into(),
        version: VERSION,
        kdf,
        salt: hex::encode(salt),
        nonce,
        data,
    })
    .map_err(|_| KeyError::Format)
}

/// Opens a `.veldra-serveur` file.
pub fn open(raw: &[u8], password: &str) -> Result<ServerKeys, KeyError> {
    let sealed: Sealed = serde_json::from_slice(raw).map_err(|_| KeyError::Format)?;
    if sealed.format != FORMAT || sealed.version != VERSION {
        return Err(KeyError::Format);
    }
    let salt = hex::decode(&sealed.salt).map_err(|_| KeyError::Format)?;
    let key = derive_key(password, &salt, sealed.kdf).map_err(|_| KeyError::Format)?;
    let plain = decrypt(&key, &sealed.nonce, &sealed.data)?;
    serde_json::from_slice::<ServerKeys>(&plain)
        .map_err(|_| KeyError::Format)?
        .checked()
}

/// Transport key derived from the direct connection token.
fn token_key(token: &str) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(b"veldra-mesh connexion directe"), token.as_bytes())
        .expand(b"cle du serveur", out.as_mut())
        .expect("32 octets sont dans les limites de HKDF");
    out
}

/// Encrypts keys for the direct connection: `{ "nonce", "data" }`.
pub fn seal_for_transport(keys: &ServerKeys, token: &str) -> Result<serde_json::Value, KeyError> {
    let plain = Zeroizing::new(serde_json::to_vec(keys).map_err(|_| KeyError::Format)?);
    let (nonce, data) = encrypt(&token_key(token), &plain)?;
    Ok(serde_json::json!({ "nonce": nonce, "data": data }))
}

pub fn open_from_transport(value: &serde_json::Value, token: &str) -> Result<ServerKeys, KeyError> {
    let nonce = value["nonce"].as_str().ok_or(KeyError::Format)?;
    let data = value["data"].as_str().ok_or(KeyError::Format)?;
    let plain = decrypt(&token_key(token), nonce, data)?;
    serde_json::from_slice::<ServerKeys>(&plain)
        .map_err(|_| KeyError::Format)?
        .checked()
}

/// Like [`seal_for_transport`], for any content (web page
/// account...).
pub fn seal_bytes_for_transport(plain: &[u8], token: &str) -> Result<serde_json::Value, KeyError> {
    let (nonce, data) = encrypt(&token_key(token), plain)?;
    Ok(serde_json::json!({ "nonce": nonce, "data": data }))
}

pub fn open_bytes_from_transport(
    value: &serde_json::Value,
    token: &str,
) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    let nonce = value["nonce"].as_str().ok_or(KeyError::Format)?;
    let data = value["data"].as_str().ok_or(KeyError::Format)?;
    decrypt(&token_key(token), nonce, data)
}

fn encrypt(key: &[u8; 32], plain: &[u8]) -> Result<(String, String), KeyError> {
    let mut nonce = [0u8; 24];
    OsRng.fill_bytes(&mut nonce);
    let data = XChaCha20Poly1305::new(key.into())
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: plain,
                aad: AAD,
            },
        )
        .map_err(|_| KeyError::Format)?;
    Ok((hex::encode(nonce), B64.encode(data)))
}

fn decrypt(key: &[u8; 32], nonce: &str, data: &str) -> Result<Zeroizing<Vec<u8>>, KeyError> {
    let nonce = hex::decode(nonce).map_err(|_| KeyError::Format)?;
    if nonce.len() != 24 {
        return Err(KeyError::Format);
    }
    let data = B64.decode(data.as_bytes()).map_err(|_| KeyError::Format)?;
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: &data,
                aad: AAD,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| KeyError::Decrypt)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };

    fn keys() -> ServerKeys {
        let mut files = BTreeMap::new();
        files.insert("iroh-key".into(), B64.encode([7u8; 32]));
        files.insert("settings.json".into(), B64.encode(b"{}"));
        files.insert("../etc/passwd".into(), B64.encode(b"x"));
        ServerKeys {
            created_at: 1,
            host: "NAS-Salon".into(),
            fingerprint: fingerprint(&files),
            files,
        }
    }

    #[test]
    fn password_encrypted_file() {
        let raw = seal(&keys(), "motdepasse123", FAST).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("NAS-Salon"));
        let back = open(&raw, "motdepasse123").unwrap();
        assert_eq!(back.host, "NAS-Salon");
        // File names outside the list are discarded.
        assert!(!back.files.contains_key("../etc/passwd"));
        assert_eq!(back.file("iroh-key").unwrap(), vec![7u8; 32]);
        assert_eq!(open(&raw, "autre").unwrap_err(), KeyError::Decrypt);
        assert_eq!(open(b"{}", "x").unwrap_err(), KeyError::Format);
    }

    #[test]
    fn transport_by_token() {
        let v = seal_for_transport(&keys(), "jeton-du-conteneur-0123456789abcdef").unwrap();
        assert!(!v.to_string().contains("NAS-Salon"));
        assert!(open_from_transport(&v, "jeton-du-conteneur-0123456789abcdef").is_ok());
        assert_eq!(
            open_from_transport(&v, "un-autre-jeton-0123456789abcdef").unwrap_err(),
            KeyError::Decrypt
        );
    }

    #[test]
    fn backup_without_key_refused() {
        let mut k = keys();
        k.files.retain(|n, _| n == "settings.json");
        assert_eq!(k.checked().unwrap_err(), KeyError::Empty);
    }

    #[test]
    fn readable_fingerprint() {
        let f = fingerprint(&keys().files);
        assert_eq!(f.chars().count(), 19);
        assert_eq!(f.matches('·').count(), 3);
    }
}
