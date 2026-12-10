//! Username reservation on the network.
//!
//! Without a central server, the uniqueness of a username rests on a signed
//! reservation (`Claim`) placed in the DHT by the background service, which
//! re-places it regularly. `NetworkRegistry` (the app) goes through the service;
//! `OfflineRegistry` checks nothing (tests, service absent).
//!
//! Known limitation: with no server or consensus, this is a "best effort" protection.
//! Two people creating the same username at the same instant, or someone who
//! deliberately overwrote a reservation, are not ruled out; the
//! most recent valid reservation wins, and its owner
//! re-places it every hour.

use serde::{Deserialize, Serialize};

use crate::identity::{verify_hex, Identity};

/// Reservation of a username (normalized form), signed by its owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Normalized username (see `pseudo::normalize`).
    pub n: String,
    /// Public key of the owner (hex).
    pub k: String,
    /// Date of the reservation (seconds).
    pub t: u64,
    /// Ed25519 signature (hex).
    pub s: String,
}

impl Claim {
    fn signable(n: &str, k: &str, t: u64) -> Vec<u8> {
        format!("veldra:pseudo:v1:{n}:{k}:{t}").into_bytes()
    }

    pub fn new(normalized: &str, owner: &Identity, t: u64) -> Self {
        let k = owner.public_key_hex();
        let s = hex::encode(owner.sign(&Self::signable(normalized, &k, t)).to_bytes());
        Self {
            n: normalized.to_owned(),
            k,
            t,
            s,
        }
    }

    pub fn verify(&self) -> bool {
        self.n.len() <= 64
            && verify_hex(&self.k, &Self::signable(&self.n, &self.k, self.t), &self.s)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("Impossible de joindre le réseau pour vérifier le pseudo.")]
    Unreachable,
}

pub trait PseudoRegistry: Send + Sync {
    /// True if another account has already reserved this normalized form.
    fn is_taken(&self, normalized: &str) -> Result<bool, RegistryError>;

    /// Places the signed reservation of this username for this identity.
    fn reserve(&self, normalized: &str, owner: &Identity) -> Result<(), RegistryError>;
}

/// App registry: asks the local service, which queries the DHT.
/// If the service or the network does not answer, creation is not
/// blocked (only the profiles of this PC are then compared).
#[derive(Debug, Default, Clone, Copy)]
pub struct NetworkRegistry;

#[derive(Deserialize)]
struct Lookup {
    owner: Option<String>,
}

impl PseudoRegistry for NetworkRegistry {
    fn is_taken(&self, normalized: &str) -> Result<bool, RegistryError> {
        let body = serde_json::json!({ "n": normalized }).to_string();
        let Ok(raw) =
            crate::local_api::request("POST", "/v1/pseudo/verifier", Some(body.as_bytes()))
        else {
            return Ok(false);
        };
        Ok(serde_json::from_slice::<Lookup>(&raw).is_ok_and(|l| l.owner.is_some()))
    }

    fn reserve(&self, normalized: &str, owner: &Identity) -> Result<(), RegistryError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        // Service absent: the reservation is given again at each session
        // opening; creation does not fail because of that.
        let _ = send_claim(&Claim::new(normalized, owner, now));
        Ok(())
    }
}

/// Hands a reservation to the service, which places it and keeps it up to date.
pub fn send_claim(claim: &Claim) -> Result<(), crate::local_api::ClientError> {
    let body = serde_json::to_vec(claim).unwrap_or_default();
    crate::local_api::request("POST", "/v1/pseudo", Some(&body)).map(|_| ())
}

/// Offline registry, used as long as the DHT node does not exist.
#[derive(Debug, Default, Clone, Copy)]
pub struct OfflineRegistry;

impl PseudoRegistry for OfflineRegistry {
    fn is_taken(&self, _normalized: &str) -> Result<bool, RegistryError> {
        Ok(false)
    }

    fn reserve(&self, _normalized: &str, _owner: &Identity) -> Result<(), RegistryError> {
        Ok(())
    }
}

#[cfg(test)]
mod claim_tests {
    use super::*;

    #[test]
    fn signed_reservation_is_verified() {
        let id = Identity::generate();
        let c = Claim::new("dams", &id, 1000);
        assert!(c.verify());
        let mut stolen = c.clone();
        stolen.n = "autre".into();
        assert!(!stolen.verify());
        let mut other_key = c;
        other_key.k = Identity::generate().public_key_hex();
        assert!(!other_key.verify());
    }
}
