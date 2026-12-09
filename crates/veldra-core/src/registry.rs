//! Réservation des pseudos sur le réseau.
//!
//! Sans serveur central, l'unicité d'un pseudo repose sur une réservation
//! signée (`Claim`) déposée dans le DHT par le service d'arrière-plan, qui la
//! redépose régulièrement. `NetworkRegistry` (l'appli) passe par le service ;
//! `OfflineRegistry` ne vérifie rien (tests, service absent).
//!
//! Limite connue : sans serveur ni consensus, c'est une protection « au mieux ».
//! Deux personnes qui créent le même pseudo au même instant, ou quelqu'un qui
//! écraserait volontairement une réservation, ne sont pas exclus ; la
//! réservation la plus récente et valide l'emporte, et son propriétaire la
//! redépose toutes les heures.

use serde::{Deserialize, Serialize};

use crate::identity::{verify_hex, Identity};

/// Réservation d'un pseudo (forme normalisée), signée par son propriétaire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Claim {
    /// Pseudo normalisé (voir `pseudo::normalize`).
    pub n: String,
    /// Clé publique du propriétaire (hex).
    pub k: String,
    /// Date de la réservation (secondes).
    pub t: u64,
    /// Signature Ed25519 (hex).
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
    /// Vrai si un autre compte a déjà réservé cette forme normalisée.
    fn is_taken(&self, normalized: &str) -> Result<bool, RegistryError>;

    /// Dépose la réservation signée de ce pseudo pour cette identité.
    fn reserve(&self, normalized: &str, owner: &Identity) -> Result<(), RegistryError>;
}

/// Registre de l'appli : demande au service local, qui interroge le DHT.
/// Si le service ou le réseau ne répondent pas, la création n'est pas
/// bloquée (seuls les profils de ce PC sont alors comparés).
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
        // Service absent : la réservation est redonnée à chaque ouverture de
        // session ; la création n'échoue pas pour ça.
        let _ = send_claim(&Claim::new(normalized, owner, now));
        Ok(())
    }
}

/// Confie une réservation au service, qui la dépose et la garde à jour.
pub fn send_claim(claim: &Claim) -> Result<(), crate::local_api::ClientError> {
    let body = serde_json::to_vec(claim).unwrap_or_default();
    crate::local_api::request("POST", "/v1/pseudo", Some(&body)).map(|_| ())
}

/// Registre hors ligne, utilisé tant que le nœud DHT n'existe pas.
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
