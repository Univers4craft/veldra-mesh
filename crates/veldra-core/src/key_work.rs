//! Preuve de travail attachée à une clé de publication.
//!
//! Créer une clé Ed25519 ne coûte rien : sans autre frein, une seule
//! personne pourrait inonder le catalogue de tout le monde en signant ses
//! fiches avec des milliers de clés. Chaque clé peut donc présenter un
//! « tampon » : un nombre `nonce` tel que SHA-256(domaine ‖ clé ‖ nonce)
//! commence par au moins `bits` zéros. Le tampon se calcule une seule fois
//! par clé, ne se signe pas (il ne prouve que du calcul) et voyage à côté
//! des fiches. Chaque bit de plus double le calcul ; les pairs accordent à
//! la clé un quota de fiches qui double avec lui (voir `veldrad::quotas`).

use sha2::{Digest, Sha256};

const DOMAIN: &[u8] = b"veldra-cle-de-publication-v1";

/// Nombre de zéros en tête obtenus par ce tampon pour cette clé (64 au plus).
/// Une clé mal formée vaut 0.
pub fn bits(publisher_hex: &str, nonce: u64) -> u32 {
    match key_bytes(publisher_hex) {
        Some(key) => leading_zeros(&digest(&key, nonce)),
        None => 0,
    }
}

/// Cherche, sur tous les cœurs, un tampon d'au moins `bits` zéros.
/// Compter environ 2^bits essais : 1 million pour 20, 130 millions pour 27.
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
    fn tampon_trouve_et_verifie() {
        let key = crate::Identity::generate().public_key_hex();
        let nonce = mine(&key, 12).unwrap();
        assert!(bits(&key, nonce) >= 12);
    }

    #[test]
    fn tampon_propre_a_une_cle() {
        let a = crate::Identity::generate().public_key_hex();
        let b = crate::Identity::generate().public_key_hex();
        let nonce = mine(&a, 16).unwrap();
        // Un tampon recopié sur une autre clé ne vaut (presque sûrement) rien.
        assert!(bits(&b, nonce) < 16);
    }

    #[test]
    fn cle_mal_formee() {
        assert_eq!(bits("zz", 0), 0);
        assert_eq!(mine("abcd", 4), None);
    }
}
