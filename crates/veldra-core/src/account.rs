//! Account management once logged in: username and password
//! change, deletion, and resuming a remembered session.
//!
//! The identity (the key pair) never changes: only its encrypted
//! wrapper is rebuilt, because the username is part of the authenticated data.

use std::fs;

use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::identity::{fingerprint_of, Identity};
use crate::profile::{
    associated_data, check_password, ProfileError, ProfileFile, ProfileStore, ProfileSummary,
    Session, FORMAT_VERSION,
};
use crate::pseudo;
use crate::registry::PseudoRegistry;
use crate::vault::{self, VaultError};

impl ProfileStore {
    /// Changes the username of account `public_key`, if it is free.
    pub fn rename(
        &self,
        public_key: &str,
        new_pseudo: &str,
        password: &str,
        registry: &dyn PseudoRegistry,
    ) -> Result<Session, ProfileError> {
        let new_pseudo = new_pseudo.trim();
        let mut file = self.find(public_key)?;
        if new_pseudo == file.pseudo {
            return Err(ProfileError::SamePseudo);
        }
        self.check_pseudo_for(new_pseudo, Some(public_key), registry)?;
        let secret = unlock(&file, password)?;
        let identity = Identity::from_secret(&secret);
        registry.reserve(&pseudo::normalize(new_pseudo), &identity)?;
        file.pseudo = new_pseudo.to_owned();
        self.reseal(&mut file, &secret, password)?;
        Ok(Session {
            pseudo: file.pseudo,
            identity,
        })
    }

    pub fn change_password(
        &self,
        public_key: &str,
        current: &str,
        new_password: &str,
    ) -> Result<(), ProfileError> {
        check_password(new_password)?;
        let mut file = self.find(public_key)?;
        let secret = unlock(&file, current)?;
        self.reseal(&mut file, &secret, new_password)
    }

    /// Deletes the account from this PC. Irreversible: the private key disappears.
    pub fn delete(&self, public_key: &str, password: &str) -> Result<(), ProfileError> {
        let file = self.find(public_key)?;
        unlock(&file, password)?;
        fs::remove_file(self.path_of(public_key))?;
        Ok(())
    }

    /// Reopens a session from the key kept by the system
    /// keychain ("Remember me").
    pub fn resume(&self, public_key: &str, secret: &[u8; 32]) -> Result<Session, ProfileError> {
        let file = self.find(public_key)?;
        let identity = Identity::from_secret(secret);
        if identity.public_key_hex() != file.public_key {
            return Err(ProfileError::BadCredentials);
        }
        Ok(Session {
            pseudo: file.pseudo,
            identity,
        })
    }

    /// Account file for a backup: the private key stays encrypted
    /// by the account password, asked for here to confirm.
    pub fn export(
        &self,
        public_key: &str,
        password: &str,
    ) -> Result<ExportedProfile, ProfileError> {
        let file = self.find(public_key)?;
        unlock(&file, password)?;
        Ok(ExportedProfile(file))
    }

    /// Puts a backed-up account back on this PC. The same account (same key) is
    /// replaced; another account carrying the same username blocks it.
    pub fn import(&self, profile: &ExportedProfile) -> Result<ProfileSummary, ProfileError> {
        let file = &profile.0;
        let key = hex::decode(&file.public_key)
            .ok()
            .and_then(|v| <[u8; 32]>::try_from(v).ok())
            .ok_or(ProfileError::Corrupted)?;
        if file.version > FORMAT_VERSION || pseudo::validate(&file.pseudo).is_err() {
            return Err(ProfileError::Corrupted);
        }
        let wanted = pseudo::normalize(&file.pseudo);
        let clash = self
            .read_all()?
            .iter()
            .any(|p| p.public_key != file.public_key && pseudo::normalize(&p.pseudo) == wanted);
        if clash {
            return Err(ProfileError::PseudoTaken);
        }
        self.write(file)?;
        Ok(ProfileSummary {
            pseudo: file.pseudo.clone(),
            fingerprint: fingerprint_of(&key),
            created_at: file.created_at,
        })
    }

    fn find(&self, public_key: &str) -> Result<ProfileFile, ProfileError> {
        self.read_all()?
            .into_iter()
            .find(|p| p.public_key == public_key)
            .ok_or(ProfileError::UnknownProfile)
    }

    fn reseal(
        &self,
        file: &mut ProfileFile,
        secret: &[u8; 32],
        password: &str,
    ) -> Result<(), ProfileError> {
        file.secret = vault::seal(
            secret,
            password,
            &associated_data(&file.pseudo, &file.public_key),
            self.kdf,
        )
        .map_err(|_| ProfileError::Corrupted)?;
        self.write(file)
    }

    fn path_of(&self, public_key: &str) -> std::path::PathBuf {
        self.dir.join(format!("{public_key}.json"))
    }
}

/// Account as it travels in a backup: private key always
/// encrypted by the account password.
#[derive(Debug, Serialize, Deserialize)]
pub struct ExportedProfile(ProfileFile);

impl ExportedProfile {
    pub fn pseudo(&self) -> &str {
        &self.0.pseudo
    }
}

impl Session {
    /// Raw private key, to be entrusted only to the system keychain.
    pub fn secret(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.identity.secret_bytes())
    }
}

fn unlock(file: &ProfileFile, password: &str) -> Result<Zeroizing<[u8; 32]>, ProfileError> {
    vault::open(
        &file.secret,
        password,
        &associated_data(&file.pseudo, &file.public_key),
    )
    .map_err(|e| match e {
        VaultError::Decrypt => ProfileError::WrongPassword,
        _ => ProfileError::Corrupted,
    })
}
