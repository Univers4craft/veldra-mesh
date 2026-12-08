//! Sauvegarde de la clé du serveur (Réglages › Serveur › Clé du serveur).
//!
//! L'identité d'un relais tient dans quelques petits fichiers de son
//! dossier de données (clés Iroh, de partage, d'import, de messagerie) et
//! ses réglages. Le jeton de la connexion directe n'en fait pas partie : il
//! est propre à chaque installation (celui du nouveau conteneur reste). Si le disque du NAS lâche, les
//! remettre sur le nouveau suffit : les autres Veldra le reconnaissent comme
//! avant, et ses fiches reviennent du réseau.
//!
//! - Fichier `.veldra-serveur` : chiffré par un mot de passe (Argon2id puis
//!   XChaCha20-Poly1305, comme la sauvegarde du profil).
//! - Entre le conteneur et l'application (connexion directe, en HTTP sur le
//!   réseau local), les clés voyagent chiffrées avec une clé tirée du jeton
//!   du conteneur (HKDF), que seuls les deux connaissent. Par SSH, le canal
//!   est déjà chiffré.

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
/// Fichiers du dossier de données qui font l'identité du serveur.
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

/// Les fichiers d'identité d'un serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerKeys {
    pub created_at: u64,
    /// Nom ou adresse du serveur, pour s'y retrouver.
    #[serde(default)]
    pub host: String,
    /// Empreinte courte (« 5A7B·91C2·E04F·3D18 »).
    #[serde(default)]
    pub fingerprint: String,
    /// Nom du fichier → contenu en base64.
    pub files: BTreeMap<String, String>,
}

impl ServerKeys {
    /// Garde seulement les fichiers permis, de taille raisonnable.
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

    /// Contenu d'un fichier.
    pub fn file(&self, name: &str) -> Option<Vec<u8>> {
        B64.decode(self.files.get(name)?.as_bytes()).ok()
    }
}

/// Empreinte lisible d'un serveur : les 8 premiers octets du SHA-256 de ses
/// clés, en 4 groupes.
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

/// Chiffre les clés par un mot de passe : contenu du fichier `.veldra-serveur`.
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

/// Ouvre un fichier `.veldra-serveur`.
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

/// Clé de transport tirée du jeton de la connexion directe.
fn token_key(token: &str) -> Zeroizing<[u8; 32]> {
    let mut out = Zeroizing::new([0u8; 32]);
    Hkdf::<Sha256>::new(Some(b"veldra-mesh connexion directe"), token.as_bytes())
        .expand(b"cle du serveur", out.as_mut())
        .expect("32 octets sont dans les limites de HKDF");
    out
}

/// Chiffre des clés pour la connexion directe : `{ "nonce", "data" }`.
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

/// Comme [`seal_for_transport`], pour n'importe quel contenu (compte de la
/// page web…).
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
    fn fichier_chiffre_par_mot_de_passe() {
        let raw = seal(&keys(), "motdepasse123", FAST).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("NAS-Salon"));
        let back = open(&raw, "motdepasse123").unwrap();
        assert_eq!(back.host, "NAS-Salon");
        // Les noms de fichier hors liste sont écartés.
        assert!(!back.files.contains_key("../etc/passwd"));
        assert_eq!(back.file("iroh-key").unwrap(), vec![7u8; 32]);
        assert_eq!(open(&raw, "autre").unwrap_err(), KeyError::Decrypt);
        assert_eq!(open(b"{}", "x").unwrap_err(), KeyError::Format);
    }

    #[test]
    fn transport_par_le_jeton() {
        let v = seal_for_transport(&keys(), "jeton-du-conteneur-0123456789abcdef").unwrap();
        assert!(!v.to_string().contains("NAS-Salon"));
        assert!(open_from_transport(&v, "jeton-du-conteneur-0123456789abcdef").is_ok());
        assert_eq!(
            open_from_transport(&v, "un-autre-jeton-0123456789abcdef").unwrap_err(),
            KeyError::Decrypt
        );
    }

    #[test]
    fn sauvegarde_sans_cle_refusee() {
        let mut k = keys();
        k.files.retain(|n, _| n == "settings.json");
        assert_eq!(k.checked().unwrap_err(), KeyError::Empty);
    }

    #[test]
    fn empreinte_lisible() {
        let f = fingerprint(&keys().files);
        assert_eq!(f.chars().count(), 19);
        assert_eq!(f.matches('·').count(), 3);
    }
}
