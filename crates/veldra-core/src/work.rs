//! Proof of work: find a nonce such that SHA-256(seed ‖ nonce)
//! starts with a given number of zero bits.
//!
//! The seed is the fingerprint of what is being protected, computed once: the cost
//! of the search does not depend on the weight of the content, but the number of bits
//! required can grow with that weight (see [`bits_for`]). Used for letters to the
//! creator and for private messages dropped at another service.

use sha2::{Digest, Sha256};

/// Bits required for `bytes` bytes: `base` up to `free` bytes, then one
/// more bit for each doubling of the weight, without exceeding `max`.
pub fn bits_for(bytes: usize, base: u32, max: u32, free: usize) -> u32 {
    let mut bits = base;
    let mut size = free;
    while bytes > size && bits < max {
        size = size.saturating_mul(2);
        bits += 1;
    }
    bits
}

/// Searches for the smallest nonce found across all processor cores
/// (16 at most).
pub fn mine(seed: &[u8; 32], bits: u32) -> u64 {
    let threads = std::thread::available_parallelism()
        .map(|n| n.get() as u64)
        .unwrap_or(1)
        .clamp(1, 16);
    let found = std::sync::atomic::AtomicU64::new(u64::MAX);
    std::thread::scope(|scope| {
        for start in 0..threads {
            let found = &found;
            scope.spawn(move || {
                let mut nonce = start;
                while nonce < found.load(std::sync::atomic::Ordering::Relaxed) {
                    if leading_zeros(&digest(seed, nonce)) >= bits {
                        found.fetch_min(nonce, std::sync::atomic::Ordering::Relaxed);
                        return;
                    }
                    nonce += threads;
                }
            });
        }
    });
    found.into_inner()
}

/// True if `nonce` proves `bits` bits of work on `seed`.
pub fn check(seed: &[u8; 32], nonce: u64, bits: u32) -> bool {
    leading_zeros(&digest(seed, nonce)) >= bits
}

pub fn digest(seed: &[u8; 32], nonce: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(seed);
    h.update(nonce.to_le_bytes());
    h.finalize().into()
}

pub fn leading_zeros(d: &[u8; 32]) -> u32 {
    let high = u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
    high.leading_zeros()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nonce_found_and_verified() {
        let seed = [7u8; 32];
        let nonce = mine(&seed, 10);
        assert!(check(&seed, nonce, 10));
        assert!(!check(&seed, nonce, 64));
    }

    #[test]
    fn bits_by_weight() {
        assert_eq!(bits_for(10, 20, 23, 1000), 20);
        assert_eq!(bits_for(1000, 20, 23, 1000), 20);
        assert_eq!(bits_for(1001, 20, 23, 1000), 21);
        assert_eq!(bits_for(1_000_000, 20, 23, 1000), 23);
    }
}
