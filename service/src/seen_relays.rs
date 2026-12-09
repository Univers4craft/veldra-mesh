//! Relais vus sur le réseau, pour la page Maillage.
//!
//! Un relais (voir `relais`) signale qu'il en est un par l'en-tête
//! `X-Veldra-Relais` de son serveur de fiches, avec un identifiant anonyme
//! tiré de sa clé de nœud : ni pseudo, ni adresse. Chaque Veldra retient
//! les relais dont il a reçu une page de fiches récemment, et ceux qui
//! viennent lui demander les siennes (le relais joint le même en-tête à ses
//! demandes) : un relais apparaît ainsi dès son premier relevé, sans
//! attendre que chaque PC le trouve au rendez-vous.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

pub const HEADER: &str = "X-Veldra-Relais";
/// Un relais pas joint depuis ce délai sort du Maillage (relevé toutes les 10 min).
const FRESH: u64 = 30 * 60;
const MAX: usize = 2000;

/// Relais vus : identifiant → (date, adresse d'où il a été vu).
static SEEN: Mutex<Option<HashMap<String, (u64, IpAddr)>>> = Mutex::new(None);
static OWN: OnceLock<String> = OnceLock::new();

/// Retient l'identifiant de ce relais (mode relais seulement).
pub fn set_own(id: String) {
    let _ = OWN.set(id);
}

/// Identifiant de ce relais, s'il en est un.
pub fn own() -> Option<&'static str> {
    OWN.get().map(String::as_str)
}

/// Identifiant anonyme d'un relais, tiré de sa clé de nœud.
pub fn own_id(node_hex: &str) -> String {
    let hash = Sha256::digest(format!("veldra-relais:{node_hex}").as_bytes());
    hex::encode(&hash[..8])
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Note un relais qui vient de répondre ou de se présenter depuis `from`.
/// Une adresse ne compte qu'un relais : un nouvel identifiant venu de la
/// même adresse remplace le précédent, ce qui empêche une seule machine de
/// remplir le Maillage de faux relais.
pub fn seen(id: &str, from: IpAddr, now: u64) {
    let id = id.trim().to_ascii_lowercase();
    if !valid(&id) {
        return;
    }
    if let Ok(mut map) = SEEN.lock() {
        let map = map.get_or_insert_with(HashMap::new);
        // Un identifiant encore frais ne change pas d'adresse : sinon une
        // autre machine pourrait le reprendre puis l'effacer.
        if matches!(map.get(&id), Some((at, ip)) if *ip != from && now.saturating_sub(*at) < FRESH)
        {
            return;
        }
        map.retain(|other, (at, ip)| {
            now.saturating_sub(*at) < FRESH && (*ip != from || *other == id)
        });
        if map.len() < MAX || map.contains_key(&id) {
            map.insert(id, (now, from));
        }
    }
}

/// Relais joints depuis moins de 30 minutes.
pub fn list(now: u64) -> Vec<String> {
    let Ok(map) = SEEN.lock() else {
        return Vec::new();
    };
    let mut ids: Vec<String> = map
        .iter()
        .flatten()
        .filter(|(_, (at, _))| now.saturating_sub(*at) < FRESH)
        .map(|(id, _)| id.clone())
        .collect();
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relays_are_kept_then_forgotten() {
        let id = own_id("abcd");
        assert_eq!(id.len(), 16);
        let ip: IpAddr = "203.0.113.7".parse().unwrap();
        seen(&id, ip, 1_000);
        seen("pas-un-id", ip, 1_000);
        assert!(list(1_100).contains(&id));
        assert!(!list(1_000 + FRESH + 1).contains(&id));
    }

    #[test]
    fn one_relay_per_address() {
        let ip: IpAddr = "198.51.100.9".parse().unwrap();
        let (a, b) = (own_id("faux-1"), own_id("faux-2"));
        seen(&a, ip, 1_200);
        seen(&b, ip, 1_201);
        let now = list(1_202);
        assert!(now.contains(&b));
        assert!(!now.contains(&a));
    }

    #[test]
    fn known_relay_keeps_its_address() {
        let real: IpAddr = "192.0.2.10".parse().unwrap();
        let fake: IpAddr = "192.0.2.66".parse().unwrap();
        let (id, other) = (own_id("vrai"), own_id("faux-3"));
        seen(&id, real, 1_300);
        seen(&id, fake, 1_301);
        seen(&other, fake, 1_302);
        let now = list(1_303);
        assert!(now.contains(&id));
        assert!(now.contains(&other));
    }
}
