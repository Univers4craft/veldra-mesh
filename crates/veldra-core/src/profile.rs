//! Local profiles: sign-up and login without a server.
//!
//! "Sign up" creates an Ed25519 identity and stores it, encrypted by the
//! password, in a file in the profiles folder. "Log in"
//! decrypts that file. Nothing is sent anywhere, except the reservation
//! of the username entrusted to the `PseudoRegistry`.

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::fsutil;
use crate::identity::{fingerprint_of, Identity};
use crate::pseudo::{self, PseudoError};
use crate::registry::{PseudoRegistry, RegistryError};
use crate::vault::{self, KdfParams, SealedSecret, VaultError};

pub const MIN_PASSWORD_LEN: usize = 10;
pub(crate) const FORMAT_VERSION: u32 = 1;

#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error(transparent)]
    Pseudo(#[from] PseudoError),
    #[error("Ce pseudo est déjà utilisé.")]
    PseudoTaken,
    #[error("Le mot de passe doit contenir au moins {MIN_PASSWORD_LEN} caractères.")]
    WeakPassword,
    #[error("Pseudo ou mot de passe incorrect.")]
    BadCredentials,
    #[error("Mot de passe actuel incorrect.")]
    WrongPassword,
    #[error("Ce compte n'existe plus sur ce PC.")]
    UnknownProfile,
    #[error("C'est déjà votre pseudo.")]
    SamePseudo,
    #[error(transparent)]
    Registry(#[from] RegistryError),
    #[error("Impossible d'enregistrer le profil sur le disque.")]
    Io(#[from] std::io::Error),
    #[error("Un fichier de profil est illisible.")]
    Corrupted,
}

/// What can be displayed of a profile without unlocking it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ProfileSummary {
    pub pseudo: String,
    pub fingerprint: String,
    pub created_at: u64,
}

#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct ProfileFile {
    pub(crate) version: u32,
    pub(crate) pseudo: String,
    pub(crate) public_key: String,
    pub(crate) created_at: u64,
    pub(crate) secret: SealedSecret,
}

impl ProfileFile {
    fn summary(&self) -> Result<ProfileSummary, ProfileError> {
        Ok(ProfileSummary {
            pseudo: self.pseudo.clone(),
            fingerprint: fingerprint_of(&decode_key(&self.public_key)?),
            created_at: self.created_at,
        })
    }
}

/// Unlocked profile, kept in memory for the duration of the session.
pub struct Session {
    pub pseudo: String,
    pub identity: Identity,
}

pub struct ProfileStore {
    pub(crate) dir: PathBuf,
    pub(crate) kdf: KdfParams,
}

impl ProfileStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            kdf: KdfParams::default(),
        }
    }

    /// Argon2id cost setting (reduced in tests).
    pub fn with_kdf(mut self, kdf: KdfParams) -> Self {
        self.kdf = kdf;
        self
    }

    pub fn list(&self) -> Result<Vec<ProfileSummary>, ProfileError> {
        let mut out: Vec<_> = self
            .read_all()?
            .iter()
            .map(ProfileFile::summary)
            .collect::<Result<_, _>>()?;
        out.sort_by_key(|p| p.pseudo.to_lowercase());
        Ok(out)
    }

    /// Checks that a username is valid and free, without creating anything.
    pub fn check_pseudo(
        &self,
        pseudo: &str,
        registry: &dyn PseudoRegistry,
    ) -> Result<(), ProfileError> {
        self.check_pseudo_for(pseudo, None, registry)
    }

    /// Like `check_pseudo`, ignoring profile `owner` (username change).
    pub(crate) fn check_pseudo_for(
        &self,
        pseudo: &str,
        owner: Option<&str>,
        registry: &dyn PseudoRegistry,
    ) -> Result<(), ProfileError> {
        pseudo::validate(pseudo)?;
        let normalized = pseudo::normalize(pseudo);
        let taken_here = self
            .read_all()?
            .iter()
            .filter(|p| Some(p.public_key.as_str()) != owner)
            .any(|p| pseudo::normalize(&p.pseudo) == normalized);
        if taken_here || registry.is_taken(&normalized)? {
            return Err(ProfileError::PseudoTaken);
        }
        Ok(())
    }

    pub fn register(
        &self,
        pseudo: &str,
        password: &str,
        registry: &dyn PseudoRegistry,
    ) -> Result<Session, ProfileError> {
        let pseudo = pseudo.trim();
        self.check_pseudo(pseudo, registry)?;
        check_password(password)?;

        let identity = Identity::generate();
        let public_key = identity.public_key_hex();
        let secret = zeroize::Zeroizing::new(identity.secret_bytes());
        let sealed = vault::seal(
            &secret,
            password,
            &associated_data(pseudo, &public_key),
            self.kdf,
        )
        .map_err(|_| ProfileError::Corrupted)?;

        registry.reserve(&pseudo::normalize(pseudo), &identity)?;

        let file = ProfileFile {
            version: FORMAT_VERSION,
            pseudo: pseudo.to_owned(),
            public_key,
            created_at: now(),
            secret: sealed,
        };
        self.write(&file)?;
        Ok(Session {
            pseudo: file.pseudo,
            identity,
        })
    }

    pub fn login(&self, pseudo: &str, password: &str) -> Result<Session, ProfileError> {
        let wanted = pseudo::normalize(pseudo.trim());
        let file = self
            .read_all()?
            .into_iter()
            .find(|p| pseudo::normalize(&p.pseudo) == wanted)
            .ok_or(ProfileError::BadCredentials)?;

        let secret = vault::open(
            &file.secret,
            password,
            &associated_data(&file.pseudo, &file.public_key),
        )
        .map_err(|e| match e {
            VaultError::Decrypt => ProfileError::BadCredentials,
            _ => ProfileError::Corrupted,
        })?;
        let identity = Identity::from_secret(&secret);
        if identity.public_key_hex() != file.public_key {
            return Err(ProfileError::Corrupted);
        }
        Ok(Session {
            pseudo: file.pseudo,
            identity,
        })
    }

    pub(crate) fn read_all(&self) -> Result<Vec<ProfileFile>, ProfileError> {
        if !self.dir.exists() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json") {
                let raw = fs::read(&path)?;
                out.push(serde_json::from_slice(&raw).map_err(|_| ProfileError::Corrupted)?);
            }
        }
        Ok(out)
    }

    pub(crate) fn write(&self, file: &ProfileFile) -> Result<(), ProfileError> {
        let target = self.dir.join(format!("{}.json", file.public_key));
        let json = serde_json::to_vec_pretty(file).map_err(|_| ProfileError::Corrupted)?;
        fsutil::write_private(&target, &json)?;
        Ok(())
    }
}

pub(crate) fn associated_data(pseudo: &str, public_key: &str) -> Vec<u8> {
    format!("veldra-profil-v{FORMAT_VERSION}\n{pseudo}\n{public_key}").into_bytes()
}

pub(crate) fn check_password(password: &str) -> Result<(), ProfileError> {
    if password.chars().count() < MIN_PASSWORD_LEN {
        return Err(ProfileError::WeakPassword);
    }
    Ok(())
}

fn decode_key(hex_key: &str) -> Result<[u8; 32], ProfileError> {
    hex::decode(hex_key)
        .ok()
        .and_then(|v| v.try_into().ok())
        .ok_or(ProfileError::Corrupted)
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}
