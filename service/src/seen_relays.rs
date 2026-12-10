//! Relays seen on the network, for the Mesh page.
//!
//! A relay (see `relay`) signals that it is one through the
//! `X-Veldra-Relais` header of its listing server, with an anonymous id
//! derived from its node key: no nickname, no address. Each Veldra remembers
//! the relays from which it recently received a page of listings, and those that
//! come to ask it for theirs (the relay attaches the same header to its
//! requests): a relay thus appears from its first sample, without
//! waiting for every PC to find it at the rendezvous.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, OnceLock};

use sha2::{Digest, Sha256};

pub const HEADER: &str = "X-Veldra-Relais";
/// A relay not reached for this long drops out of the Mesh (sampled every 10 min).
const FRESH: u64 = 30 * 60;
const MAX: usize = 2000;

/// Relays seen: id -> (date, address it was seen from).
static SEEN: Mutex<Option<HashMap<String, (u64, IpAddr)>>> = Mutex::new(None);
static OWN: OnceLock<String> = OnceLock::new();

/// Remembers this relay's id (relay mode only).
pub fn set_own(id: String) {
    let _ = OWN.set(id);
}

/// This relay's id, if it is one.
pub fn own() -> Option<&'static str> {
    OWN.get().map(String::as_str)
}

/// Anonymous id of a relay, derived from its node key.
pub fn own_id(node_hex: &str) -> String {
    let hash = Sha256::digest(format!("veldra-relais:{node_hex}").as_bytes());
    hex::encode(&hash[..8])
}

fn valid(id: &str) -> bool {
    id.len() == 16 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Records a relay that has just answered or introduced itself from `from`.
/// An address counts for only one relay: a new id coming from the
/// same address replaces the previous one, which prevents a single machine from
/// filling the Mesh with fake relays.
pub fn seen(id: &str, from: IpAddr, now: u64) {
    let id = id.trim().to_ascii_lowercase();
    if !valid(&id) {
        return;
    }
    if let Ok(mut map) = SEEN.lock() {
        let map = map.get_or_insert_with(HashMap::new);
        // A still-fresh id does not change address: otherwise another
        // machine could take it over and then erase it.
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

/// Relays reached within the last 30 minutes.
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
