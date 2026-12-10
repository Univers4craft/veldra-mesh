//! Identity of a user: an Ed25519 key pair.
//!
//! The public key is the true identity on the network; the username is
//! only a label. The private key never leaves the PC and is written to
//! disk only encrypted (see `profile`).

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

    /// Short fingerprint displayed next to the username ("alice·4F2A") to
    /// tell apart two accounts that would carry the same name.
    pub fn fingerprint(&self) -> String {
        fingerprint_of(self.public_key().as_bytes())
    }

    pub fn sign(&self, message: &[u8]) -> Signature {
        self.signing_key.sign(message)
    }

    /// X25519 encryption key derived from the same identity: one can write to
    /// someone knowing only their public key (see `seal`).
    pub fn box_key(&self) -> crate::seal::BoxKey {
        crate::seal::BoxKey::from_bytes(self.signing_key.to_scalar_bytes())
    }
}

/// Checks an Ed25519 signature given in hexadecimal (key and signature).
pub fn verify_hex(public_key_hex: &str, message: &[u8], signature_hex: &str) -> bool {
    let key: Option<[u8; 32]> = hex::decode(public_key_hex)
        .ok()
        .and_then(|v| v.try_into().ok());
    let sig: Option<[u8; 64]> = hex::decode(signature_hex)
        .ok()
        .and_then(|v| v.try_into().ok());
    match (key, sig) {
        (Some(key), Some(sig)) => VerifyingKey::from_bytes(&key)
            // `verify_strict`: rejects small-order keys and
            // malleable signatures, which `verify` accepts.
            .is_ok_and(|k| {
                k.verify_strict(message, &Signature::from_bytes(&sig))
                    .is_ok()
            }),
        _ => false,
    }
}

/// Signing key specific to a service use (imported listings,
/// shares), kept in a file readable only by the user.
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

/// 8 characters (32 bits): with 4, forging a lookalike "alice·4F2A" only
/// took a few tens of thousands of attempts (under a second).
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
