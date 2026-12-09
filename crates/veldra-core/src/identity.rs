//! Identité d'un utilisateur : une paire de clés Ed25519.
//!
//! La clé publique est la véritable identité sur le réseau ; le pseudo n'est
//! qu'une étiquette. La clé privée ne quitte jamais le PC et n'est écrite sur
//! le disque que chiffrée (voir `profile`).

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand_core::OsRng;

pub struct Identity {
    signing_key: SigningKey,
}

impl Identity {
    pub fn generate() -> Self {
        Self {
            signing_key: SigningKey::generate(&mut OsRng),
        }
    }

    pub fn from_secret(secret: &[u8; 32]) -> Self {
        Self {
            signing_key: SigningKey::from_bytes(secret),
        }
    }

    pub fn secret_bytes(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    pub fn public_key(&self) -> VerifyingKey {
        self.signing_key.verifying_key()
    }

    pub fn public_key_hex(&self) -> String {
        hex::encode(self.public_key().as_bytes())
    }

    /// Empreinte courte affichée à côté du pseudo (« alice·4F2A ») pour
    /// distinguer deux comptes qui porteraient le même nom.
    pub fn fingerprint(&self) -> String {
        fingerprint_of(self.public_key().as_bytes())
    }

    pub fn sign(&self, message: &[u8]) -> Signature {
        self.signing_key.sign(message)
    }

    /// Clé de chiffrement X25519 tirée de la même identité : on peut écrire à
    /// quelqu'un en ne connaissant que sa clé publique (voir `seal`).
    pub fn box_key(&self) -> crate::seal::BoxKey {
        crate::seal::BoxKey::from_bytes(self.signing_key.to_scalar_bytes())
    }
}

/// Vérifie une signature Ed25519 donnée en hexadécimal (clé et signature).
pub fn verify_hex(public_key_hex: &str, message: &[u8], signature_hex: &str) -> bool {
    let key: Option<[u8; 32]> = hex::decode(public_key_hex)
        .ok()
        .and_then(|v| v.try_into().ok());
    let sig: Option<[u8; 64]> = hex::decode(signature_hex)
        .ok()
        .and_then(|v| v.try_into().ok());
    match (key, sig) {
        (Some(key), Some(sig)) => VerifyingKey::from_bytes(&key)
            // `verify_strict` : refuse les clés de petit ordre et les
            // signatures malléables, qu'accepte `verify`.
            .is_ok_and(|k| {
                k.verify_strict(message, &Signature::from_bytes(&sig))
                    .is_ok()
            }),
        _ => false,
    }
}

/// Clé de signature propre à un usage du service (fiches importées,
/// partages), gardée dans un fichier lisible par le seul utilisateur.
pub fn load_or_create(path: &std::path::Path) -> std::io::Result<Identity> {
    if let Ok(raw) = std::fs::read_to_string(path) {
        if let Some(bytes) = hex::decode(raw.trim())
            .ok()
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
        {
            return Ok(Identity::from_secret(&bytes));
        }
    }
    let id = Identity::generate();
    crate::fsutil::write_private(path, hex::encode(id.secret_bytes()).as_bytes())?;
    Ok(id)
}

/// 8 caractères (32 bits) : avec 4, fabriquer un sosie « alice·4F2A » ne
/// demandait que quelques dizaines de milliers d'essais (moins d'une seconde).
pub fn fingerprint_of(public_key: &[u8; 32]) -> String {
    hex::encode_upper(&public_key[..4])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::Verifier;

    #[test]
    fn signed_and_verified() {
        let id = Identity::generate();
        let sig = id.sign(b"fiche");
        assert!(id.public_key().verify(b"fiche", &sig).is_ok());
        assert!(id.public_key().verify(b"autre", &sig).is_err());
    }

    #[test]
    fn persistent_service_key() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cle");
        let a = load_or_create(&path).unwrap();
        let b = load_or_create(&path).unwrap();
        assert_eq!(a.public_key_hex(), b.public_key_hex());
    }

    #[test]
    fn eight_character_fingerprint() {
        assert_eq!(Identity::generate().fingerprint().len(), 8);
    }
}
