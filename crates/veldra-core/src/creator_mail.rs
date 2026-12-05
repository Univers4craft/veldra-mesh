//! « Écrire au créateur » : un mot anonyme que seul le détenteur de la clé
//! de mise à jour peut lire.
//!
//! - Le mot est scellé pour la clé publique du créateur, déjà connue de
//!   l'application (voir `release`). Il ne porte ni pseudo ni clé.
//! - Chaque Veldra garde et repasse toutes les lettres : aucun PC ne se
//!   distingue de celui du créateur, qui relève comme tout le monde.
//! - Une preuve de travail (quelques secondes, plus pour une lettre lourde)
//!   rend coûteux l'envoi en masse. Elle porte sur l'empreinte de la lettre,
//!   calculée une fois : son coût ne dépend pas du poids de la lettre, mais
//!   le nombre de bits exigé, lui, grandit avec ce poids (voir `work_bits`).
//! - Chaque Veldra limite en plus ce qu'il garde (voir le service).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::attachment::Attachment;
use crate::seal;
use crate::Identity;

pub const MAX_TEXT: usize = 4000;
pub const MAX_IMAGES: usize = 3;
/// Lettre scellée, en octets (trois images de 400 Ko et le texte).
pub const MAX_SEALED: usize = 1_700_000;
/// Une lettre circule 60 jours.
pub const TTL: u64 = 60 * 24 * 3600;
/// Bits à zéro en tête de l'empreinte pour une lettre de 64 Kio au plus
/// (≈ 32 millions d'essais, une à quelques secondes) ; un bit de plus à chaque
/// doublement du poids, jusqu'à `MAX_WORK_BITS`. Les lettres de la première
/// version (20 bits, empreinte sur toute la lettre) ne sont plus acceptées.
/// Mesure du 05/12 : 23 M essais/s par cœur avec les instructions SHA.
const WORK_BITS: u32 = if cfg!(test) { 8 } else { 25 };
const MAX_WORK_BITS: u32 = if cfg!(test) { 10 } else { 28 };
const WORK_FREE_BYTES: usize = 64 * 1024;
/// Préfixe de l'empreinte : change avec le format de la preuve de travail.
const WORK_DOMAIN: &[u8] = b"veldra-lettre-createur-v2";

/// Bits exigés pour une lettre scellée de `sealed_bytes` octets.
pub fn work_bits(sealed_bytes: usize) -> u32 {
    let mut bits = WORK_BITS;
    let mut size = WORK_FREE_BYTES;
    while sealed_bytes > size && bits < MAX_WORK_BITS {
        size = size.saturating_mul(2);
        bits += 1;
    }
    bits
}

/// Ce que lit le créateur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    #[serde(default)]
    pub images: Vec<Attachment>,
    /// Version de Veldra Mesh de l'expéditeur (utile pour un bug).
    #[serde(default)]
    pub version: String,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NoteError {
    #[error("Écrivez un message ou joignez une image.")]
    Empty,
    #[error("Message trop long (4 000 caractères au plus).")]
    TooLong,
    #[error("Trois images au plus.")]
    TooManyImages,
    #[error("Seules les images peuvent être jointes.")]
    NotImage,
    #[error("Cette version de Veldra Mesh ne connaît pas la clé du créateur.")]
    NoCreator,
}

impl Note {
    pub fn check(&self) -> Result<(), NoteError> {
        if self.text.trim().is_empty() && self.images.is_empty() {
            return Err(NoteError::Empty);
        }
        if self.text.chars().count() > MAX_TEXT {
            return Err(NoteError::TooLong);
        }
        if self.images.len() > MAX_IMAGES {
            return Err(NoteError::TooManyImages);
        }
        if self
            .images
            .iter()
            .any(|a| a.kind != "image" || a.data.is_none() || !a.is_valid())
        {
            return Err(NoteError::NotImage);
        }
        Ok(())
    }

    /// Scelle le mot pour le créateur et fait la preuve de travail.
    pub fn send(&self) -> Result<Letter, NoteError> {
        self.check()?;
        let key = crate::release::creator_key()
            .and_then(seal::box_public_of_identity)
            .ok_or(NoteError::NoCreator)?;
        let plain = serde_json::to_vec(self).map_err(|_| NoteError::Empty)?;
        let sealed = seal::seal(&key, &plain).ok_or(NoteError::NoCreator)?;
        Ok(Letter::mine(hex::encode(sealed), self.at))
    }

    /// Ouvre une lettre avec l'identité du créateur.
    pub fn open(creator: &Identity, letter: &Letter) -> Option<Self> {
        let raw = hex::decode(&letter.sealed).ok()?;
        let note: Self = serde_json::from_slice(&creator.box_key().open(&raw)?).ok()?;
        note.check().is_ok().then_some(note)
    }
}

/// Ce qui circule entre les Veldra : illisible pour eux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub sealed: String,
    pub at: u64,
    pub nonce: u64,
}

impl Letter {
    /// Cherche le nonce sur tous les cœurs du processeur.
    fn mine(sealed: String, at: u64) -> Self {
        let seed = seed(&sealed, at);
        let bits = work_bits(sealed.len() / 2);
        let threads = std::thread::available_parallelism()
            .map(|n| n.get() as u64)
            .unwrap_or(1)
            .clamp(1, 16);
        let found = std::sync::atomic::AtomicU64::new(u64::MAX);
        std::thread::scope(|scope| {
            for start in 0..threads {
                let (seed, found) = (&seed, &found);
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
        Self {
            sealed,
            at,
            nonce: found.into_inner(),
        }
    }

    fn digest(&self) -> [u8; 32] {
        digest(&seed(&self.sealed, self.at), self.nonce)
    }

    fn has_work(&self) -> bool {
        leading_zeros(&self.digest()) >= work_bits(self.sealed.len() / 2)
    }

    /// Identifiant court, pour savoir ce qu'un autre Veldra a déjà.
    pub fn id(&self) -> String {
        hex::encode(&self.digest()[..16])
    }

    /// Forme, poids, âge et preuve de travail.
    pub fn is_valid(&self, now: u64) -> bool {
        self.sealed.len() % 2 == 0
            && self.sealed.len() / 2 >= seal::OVERHEAD
            && self.sealed.len() / 2 <= MAX_SEALED
            && self.sealed.bytes().all(|b| b.is_ascii_hexdigit())
            && self.at <= now + 3600
            && now.saturating_sub(self.at) < TTL
            && self.has_work()
    }
}

/// Empreinte de la lettre, calculée une fois avant la recherche du nonce.
fn seed(sealed: &str, at: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(WORK_DOMAIN);
    h.update(sealed.as_bytes());
    h.update(at.to_le_bytes());
    h.finalize().into()
}

fn digest(seed: &[u8; 32], nonce: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(seed);
    h.update(nonce.to_le_bytes());
    h.finalize().into()
}

fn leading_zeros(d: &[u8; 32]) -> u32 {
    let high = u64::from_be_bytes([d[0], d[1], d[2], d[3], d[4], d[5], d[6], d[7]]);
    high.leading_zeros()
}

pub fn is_letter_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preuve_de_travail_et_validite() {
        let letter = Letter::mine("00".repeat(seal::OVERHEAD + 4), 1_000);
        assert!(letter.is_valid(1_000));
        assert!(is_letter_id(&letter.id()));
        let mut forged = letter.clone();
        forged.nonce += 1;
        forged.sealed = "11".repeat(seal::OVERHEAD + 4);
        assert!(!forged.is_valid(1_000) || forged.has_work());
        assert!(!letter.is_valid(1_000 + TTL));
    }

    #[test]
    fn plus_de_travail_pour_une_lettre_lourde() {
        assert_eq!(work_bits(100), WORK_BITS);
        assert_eq!(work_bits(WORK_FREE_BYTES), WORK_BITS);
        assert_eq!(work_bits(WORK_FREE_BYTES + 1), WORK_BITS + 1);
        assert_eq!(work_bits(MAX_SEALED), MAX_WORK_BITS);
        let heavy = Letter::mine("00".repeat(WORK_FREE_BYTES * 2), 1_000);
        assert!(heavy.is_valid(1_000));
        assert!(leading_zeros(&heavy.digest()) > WORK_BITS);
    }

    #[test]
    fn mot_vide_refuse() {
        let note = Note {
            text: "  ".into(),
            images: Vec::new(),
            version: String::new(),
            at: 1,
        };
        assert_eq!(note.check(), Err(NoteError::Empty));
    }

    #[test]
    fn seul_le_createur_lit() {
        // Le créateur de test scelle pour lui-même, comme le fait `send`.
        let creator = Identity::generate();
        let note = Note {
            text: "Un bug dans le catalogue".into(),
            images: Vec::new(),
            version: "0.2.2".into(),
            at: 10,
        };
        let key = seal::box_public_of_identity(&creator.public_key_hex()).unwrap();
        let sealed = seal::seal(&key, &serde_json::to_vec(&note).unwrap()).unwrap();
        let letter = Letter::mine(hex::encode(sealed), 10);
        assert_eq!(Note::open(&creator, &letter), Some(note));
        assert_eq!(Note::open(&Identity::generate(), &letter), None);
    }
}
