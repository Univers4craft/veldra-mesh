//! Preuve de travail : trouver un nonce tel que SHA-256(graine ‖ nonce)
//! commence par un nombre donné de bits à zéro.
//!
//! La graine est l'empreinte de ce qu'on protège, calculée une fois : le coût
//! de la recherche ne dépend pas du poids du contenu, mais le nombre de bits
//! exigé peut grandir avec ce poids (voir [`bits_for`]). Sert aux lettres au
//! créateur et aux messages privés déposés chez un autre service.

use sha2::{Digest, Sha256};

/// Bits exigés pour `bytes` octets : `base` jusqu'à `free` octets, puis un
/// bit de plus à chaque doublement du poids, sans dépasser `max`.
pub fn bits_for(bytes: usize, base: u32, max: u32, free: usize) -> u32 {
    let mut bits = base;
    let mut size = free;
    while bytes > size && bits < max {
        size = size.saturating_mul(2);
        bits += 1;
    }
    bits
}

/// Cherche le plus petit nonce trouvé sur tous les cœurs du processeur
/// (16 au plus).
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

/// Vrai si `nonce` prouve `bits` bits de travail sur `seed`.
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
    fn nonce_trouve_et_verifie() {
        let seed = [7u8; 32];
        let nonce = mine(&seed, 10);
        assert!(check(&seed, nonce, 10));
        assert!(!check(&seed, nonce, 64));
    }

    #[test]
    fn bits_selon_le_poids() {
        assert_eq!(bits_for(10, 20, 23, 1000), 20);
        assert_eq!(bits_for(1000, 20, 23, 1000), 20);
        assert_eq!(bits_for(1001, 20, 23, 1000), 21);
        assert_eq!(bits_for(1_000_000, 20, 23, 1000), 23);
    }
}
