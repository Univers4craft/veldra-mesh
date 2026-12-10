//! System keychain (Secret Service, Windows, macOS) behind
//! the `SecretStore` interface.
//! Calls are blocking: they are always made off the main thread.

use crate::paths::APP_ID;
use crate::secrets::{SecretError, SecretStore};

pub struct Keychain;

fn entry(key: &str) -> Result<keyring::Entry, SecretError> {
    if relay() {
        return Err(SecretError("pas de trousseau sur un serveur relais".into()));
    }
    keyring::Entry::new(APP_ID, key).map_err(|e| SecretError(e.to_string()))
}

/// Relay on a server (Settings › Server): no desktop keychain,
/// we do not even try to reach it.
fn relay() -> bool {
    std::env::var_os("VELDRA_RELAIS").is_some()
}

impl SecretStore for Keychain {
    fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        if relay() {
            return Ok(None);
        }
        match entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(SecretError(e.to_string())),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), SecretError> {
        entry(key)?
            .set_password(value)
            .map_err(|e| SecretError(e.to_string()))
    }

    fn delete(&self, key: &str) -> Result<(), SecretError> {
        match entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(SecretError(e.to_string())),
        }
    }
}
