//! Pseudos réservés sur le réseau (voir `veldra_core::registry`).
//!
//! Une réservation est rangée dans le DHT (BEP 44, valeur modifiable) à une
//! adresse tirée du pseudo lui-même : n'importe quel Veldra peut donc la
//! retrouver à partir du seul pseudo. La valeur est la réservation signée
//! par le propriétaire ; seule une signature valide compte. Ce service
//! redépose toutes les heures les réservations des comptes de ce PC, car le
//! DHT oublie une valeur au bout de quelques heures.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use mainline::{Dht, MutableItem, SigningKey};
use sha2::{Digest, Sha256};
use veldra_core::Claim;

const REPUBLISH_EVERY: Duration = Duration::from_secs(3600);
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(7);

pub struct Pseudos {
    dht: Dht,
    file: PathBuf,
    mine: Mutex<BTreeMap<String, Claim>>,
}

impl Pseudos {
    pub fn start(dht: Dht, file: PathBuf) -> Arc<Self> {
        let mine = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        let me = Arc::new(Self {
            dht,
            file,
            mine: Mutex::new(mine),
        });
        let worker = me.clone();
        let _ = thread::Builder::new()
            .name("pseudos".into())
            .spawn(move || loop {
                // Laisse le temps au nœud de rejoindre le réseau.
                thread::sleep(Duration::from_secs(60));
                worker.republish();
                crate::disk_sleep::pause_blocking(REPUBLISH_EVERY);
            });
        me
    }

    /// Propriétaire actuel du pseudo (clé publique), ou `None` s'il est libre
    /// ou si le réseau n'a pas répondu à temps.
    pub fn owner(&self, normalized: &str) -> Option<String> {
        if let Some(c) = self.mine.lock().ok()?.get(normalized) {
            return Some(c.k.clone());
        }
        self.lookup(normalized).map(|c| c.k)
    }

    /// Garde la réservation d'un compte de ce PC et la dépose tout de suite.
    pub fn reserve(&self, claim: Claim) -> Result<(), String> {
        if !claim.verify() {
            return Err("Réservation invalide.".into());
        }
        if let Some(other) = self.lookup(&claim.n).filter(|c| c.k != claim.k) {
            return Err(format!("Pseudo déjà réservé par {}", &other.k[..8]));
        }
        if let Ok(mut mine) = self.mine.lock() {
            mine.insert(claim.n.clone(), claim.clone());
            let _ = veldra_core::fsutil::write_private(
                &self.file,
                &serde_json::to_vec(&*mine).unwrap_or_default(),
            );
        }
        let dht = self.dht.clone();
        thread::spawn(move || put(&dht, &claim));
        Ok(())
    }

    fn republish(&self) {
        let claims: Vec<Claim> = self
            .mine
            .lock()
            .map(|m| m.values().cloned().collect())
            .unwrap_or_default();
        for claim in claims {
            put(&self.dht, &claim);
        }
    }

    /// Réservation valide la plus récente trouvée dans le DHT.
    fn lookup(&self, normalized: &str) -> Option<Claim> {
        let key = signer(normalized).verifying_key().to_bytes();
        let dht = self.dht.clone();
        let wanted = normalized.to_owned();
        let (tx, rx) = std::sync::mpsc::channel();
        thread::spawn(move || {
            #[allow(deprecated)]
            let best = dht
                .get_mutable(&key, None, None)
                .filter_map(|item| {
                    let claim: Claim = serde_json::from_slice(item.value()).ok()?;
                    (claim.n == wanted && claim.verify()).then_some((item.seq(), claim))
                })
                .max_by_key(|(seq, _)| *seq)
                .map(|(_, c)| c);
            let _ = tx.send(best);
        });
        rx.recv_timeout(LOOKUP_TIMEOUT).ok().flatten()
    }
}

/// Clé d'écriture de l'adresse d'un pseudo : tirée du pseudo, donc connue
/// de tous. Elle ne fait que situer la valeur ; c'est la signature du
/// propriétaire, dans la valeur, qui fait foi.
fn signer(normalized: &str) -> SigningKey {
    let seed: [u8; 32] = Sha256::digest(format!("veldra:pseudo:v1:{normalized}")).into();
    SigningKey::from_bytes(&seed)
}

fn put(dht: &Dht, claim: &Claim) {
    let Ok(value) = serde_json::to_vec(claim) else {
        return;
    };
    // Numéro de version = l'heure : un nouveau dépôt remplace toujours l'ancien.
    let seq = crate::import::text::now() as i64;
    let item = MutableItem::new(signer(&claim.n), &value, seq, None);
    #[allow(deprecated)]
    let result = dht.put_mutable(item, None);
    if let Err(e) = result {
        eprintln!("pseudo « {} » : dépôt impossible ({e})", claim.n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::Identity;

    #[test]
    fn reservation_is_found_by_pseudo() {
        let testnet = mainline::Testnet::builder(10).build().unwrap();
        let dht = || {
            // Sur 127.0.0.1 comme le testnet, et amorcé avant usage : sous
            // Windows un nœud tout neuf rate sinon parfois son premier dépôt.
            let dht = Dht::builder()
                .bootstrap(&testnet.bootstrap)
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .build()
                .unwrap();
            #[allow(deprecated)]
            let bootstrapped_ok = dht.bootstrapped();
            assert!(bootstrapped_ok, "amorçage sur le testnet");
            dht
        };
        let dir = tempfile::tempdir().unwrap();
        let a = Pseudos::start(dht(), dir.path().join("a.json"));
        let b = Pseudos::start(dht(), dir.path().join("b.json"));
        let id = Identity::generate();
        let claim = Claim::new("dams", &id, 10);
        put(&a.dht, &claim);
        assert_eq!(b.owner("dams"), Some(id.public_key_hex()));
        assert_eq!(b.owner("personne"), None);
        // Un autre ne peut pas réserver un pseudo déjà pris.
        let other = Claim::new("dams", &Identity::generate(), 20);
        assert!(b.reserve(other).is_err());
    }
}
