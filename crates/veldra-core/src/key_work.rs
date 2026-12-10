//! Proof of work attached to a publishing key.
//!
//! Creating an Ed25519 key costs nothing: with no other brake, a single
//! person could flood everyone's catalogue by signing their
//! listings with thousands of keys. Each key can therefore present a
//! "stamp": a number `nonce` such that SHA-256(domain ‖ key ‖ nonce)
//! starts with at least `bits` zeros. The stamp is computed only once
//! per key, is not signed (it only proves computation) and travels alongside
//! the listings. Each extra bit doubles the computation; peers grant
//! the key a listing quota that doubles with it (see `veldrad::quotas`).

use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"veldra-cle-de-publication-v1";

/// Number of leading zeros obtained by this stamp for this key (64 at most).
/// A malformed key is worth 0.
pub fn bits(publisher_hex: &str, nonce: u64) -> u32 {
    match key_bytes(publisher_hex) {
        Some(key) => leading_zeros(&digest(&key, nonce)),
        None => 0,
    }
}

/// Searches, across all cores, for a stamp of at least `bits` zeros.
/// Expect about 2^bits attempts: 1 million for 20, 130 million for 27.
pub fn mine(publisher_hex: &str, bits: u32) -> Option<u64> {
    let key = key_bytes(publisher_hex)?;
    let threads = std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(1)
        .clamp(1, 8);
    let found = std::sync::atomic::AtomicU64::new(u64::MAX);
    std::thread::scope(|scope| {
        for start in 0..threads {
            let (key, found) = (&key, &found);
            scope.spawn(move || {
                let mut nonce = start;
                while nonce < found.load(std::sync::atomic::Ordering::Relaxed) {
                    if leading_zeros(&digest(key, nonce)) >= bits {
                        found.fetch_min(nonce, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    nonce += threads;
                }
            });
        }
    });
    Some(found.into_inner()).filter(|n| *n != u64::MAX)
}

fn key_bytes(publisher_hex: &str) -> Option<[u8; 32]> {
    hex::decode(publisher_hex).ok()?.try_into().ok()
}

fn digest(key: &[u8; 32], nonce: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(DOMAIN);
    h.update(key);
    h.update(nonce.to_le_bytes());
    h.finalize().into()
}

fn leading_zeros(d: &[u8; 32]) -> u32 {
    let high = u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
    high.leading_zeros()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamp_found_and_verified() {
        let key = crate::Identity::generate().public_key_hex();
        let nonce = mine(&key, 12).unwrap();
        assert!(bits(&key, nonce) >= 12);
    }

    #[test]
    fn stamp_specific_to_a_key() {
        let a = crate::Identity::generate().public_key_hex();
        let b = crate::Identity::generate().public_key_hex();
        let nonce = mine(&a, 16).unwrap();
        // A stamp copied onto another key is worth (almost surely) nothing.
        assert!(bits(&b, nonce) < 16);
    }

    #[test]
    fn malformed_key() {
        assert_eq!(bits("zz", 0), 0);
        assert_eq!(mine("abcd", 4), None);
    }
}
