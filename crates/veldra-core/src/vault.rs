//! Chiffrement de la clé privée par le mot de passe de l'utilisateur.
//!
//! Le mot de passe passe par Argon2id pour obtenir une clé de 32 octets, qui
//! chiffre la clé privée avec XChaCha20-Poly1305. Les données associées lient
//! le chiffré au pseudo et à la clé publique : modifier l'un des deux dans le
//! fichier rend le déchiffrement impossible.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

/// Coût d'Argon2id. Les valeurs par défaut prennent environ une demi-seconde
/// sur un PC récent : indolore à la connexion, coûteux pour qui tente des
/// millions de mots de passe sur un fichier volé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

/// Plafonds vérifiés avant tout calcul : un fichier de profil modifié ne doit
/// pas pouvoir demander des gigaoctets de mémoire ou des minutes de calcul.
pub const MAX_MEMORY_KIB: u32 = 256 * 1024;
pub const MAX_ITERATIONS: u32 = 10;
pub const MAX_PARALLELISM: u32 = 8;

impl KdfParams {
    pub fn within_limits(&self) -> bool {
        self.memory_kib <= MAX_MEMORY_KIB
            && (1..=MAX_ITERATIONS).contains(&self.iterations)
            && (1..=MAX_PARALLELISM).contains(&self.parallelism)
    }
}

impl Default for KdfParams {
    fn default() -> Self {
        Self {
            memory_kib: 64 * 1024,
            iterations: 3,
            parallelism: 1,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SealedSecret {
    pub kdf: KdfParams,
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("Mot de passe incorrect ou fichier de profil modifié.")]
    Decrypt,
    #[error("Fichier de profil illisible.")]
    Corrupted,
    #[error("Paramètres de chiffrement invalides.")]
    Params,
}

pub fn seal(
    secret: &[u8; 32],
    password: &str,
    associated: &[u8],
    kdf: KdfParams,
) -> Result<SealedSecret, VaultError> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    OsRng.fill_bytes(&mut salt);
    OsRng.fill_bytes(&mut nonce);

    let key = derive_key(password, &salt, kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let ciphertext = cipher
        .encrypt(
            XNonce::from_slice(&nonce),
            Payload {
                msg: secret,
                aad: associated,
            },
        )
        .map_err(|_| VaultError::Params)?;

    Ok(SealedSecret {
        kdf,
        salt: hex::encode(salt),
        nonce: hex::encode(nonce),
        ciphertext: hex::encode(ciphertext),
    })
}

pub fn open(
    sealed: &SealedSecret,
    password: &str,
    associated: &[u8],
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    let salt = hex::decode(&sealed.salt).map_err(|_| VaultError::Corrupted)?;
    let nonce = hex::decode(&sealed.nonce).map_err(|_| VaultError::Corrupted)?;
    let ciphertext = hex::decode(&sealed.ciphertext).map_err(|_| VaultError::Corrupted)?;
    if nonce.len() != 24 {
        return Err(VaultError::Corrupted);
    }

    let key = derive_key(password, &salt, sealed.kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let plain = Zeroizing::new(
        cipher
            .decrypt(
                XNonce::from_slice(&nonce),
                Payload {
                    msg: &ciphertext,
                    aad: associated,
                },
            )
            .map_err(|_| VaultError::Decrypt)?,
    );

    let mut secret = Zeroizing::new([0u8; 32]);
    if plain.len() != secret.len() {
        return Err(VaultError::Corrupted);
    }
    secret.copy_from_slice(&plain);
    Ok(secret)
}

pub(crate) fn derive_key(
    password: &str,
    salt: &[u8],
    kdf: KdfParams,
) -> Result<Zeroizing<[u8; 32]>, VaultError> {
    if !kdf.within_limits() {
        return Err(VaultError::Params);
    }
    let params = Params::new(kdf.memory_kib, kdf.iterations, kdf.parallelism, Some(32))
        .map_err(|_| VaultError::Params)?;
    let mut key = Zeroizing::new([0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|_| VaultError::Params)?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FAST: KdfParams = KdfParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };

    #[test]
    fn oversized_parameters_refused_before_computation() {
        let huge = KdfParams {
            memory_kib: 4 * 1024 * 1024,
            iterations: 1,
            parallelism: 1,
        };
        assert!(matches!(
            seal(&[7u8; 32], "mot de passe", b"", huge),
            Err(VaultError::Params)
        ));
        let slow = KdfParams {
            memory_kib: 64,
            iterations: 1_000_000,
            parallelism: 1,
        };
        assert!(!slow.within_limits());
        assert!(KdfParams::default().within_limits());
    }

    #[test]
    fn encrypted_then_decrypted() {
        let secret = [7u8; 32];
        let sealed = seal(&secret, "un mot de passe", b"aad", FAST).unwrap();
        assert_eq!(*open(&sealed, "un mot de passe", b"aad").unwrap(), secret);
    }

    #[test]
    fn refuses_wrong_password_or_modified_data() {
        let sealed = seal(&[1u8; 32], "bon", b"aad", FAST).unwrap();
        assert!(matches!(
            open(&sealed, "mauvais", b"aad"),
            Err(VaultError::Decrypt)
        ));
        assert!(matches!(
            open(&sealed, "bon", b"autre"),
            Err(VaultError::Decrypt)
        ));
    }

    #[test]
    fn secret_does_not_appear_in_clear() {
        let secret = [0xAB; 32];
        let sealed = seal(&secret, "x", b"", FAST).unwrap();
        assert!(!sealed.ciphertext.contains(&hex::encode(secret)));
    }
}
