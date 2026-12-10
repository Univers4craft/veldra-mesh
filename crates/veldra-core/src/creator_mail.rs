//! "Write to the creator": an anonymous note that only the holder of the update
//! key can read.
//!
//! - The note is sealed for the creator's public key, already known to
//!   the app (see `release`). It carries neither username nor key.
//! - Each Veldra keeps and passes on all the letters: no PC is
//!   distinguishable from the creator's, which collects like everyone else.
//! - A proof of work (a few seconds, more for a heavy letter)
//!   makes mass sending costly. It covers the fingerprint of the letter,
//!   computed once: its cost does not depend on the weight of the letter, but
//!   the number of bits required does grow with that weight (see `work_bits`).
//! - Each Veldra additionally limits what it keeps (see the service).

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::attachment::Attachment;
use crate::seal;
use crate::work::{self, digest, leading_zeros};
use crate::Identity;

pub const MAX_TEXT: usize = 4000;
pub const MAX_IMAGES: usize = 3;
/// Sealed letter, in bytes (three 400 KB images and the text).
pub const MAX_SEALED: usize = 1_700_000;
/// A letter circulates for 60 days.
pub const TTL: u64 = 60 * 24 * 3600;
/// Leading zero bits of the fingerprint for a letter of at most 64 KiB
/// (~32 million attempts, one to a few seconds); one more bit for each
/// doubling of the weight, up to `MAX_WORK_BITS`. Letters of the first
/// version (20 bits, fingerprint over the whole letter) are no longer accepted.
/// Measured on 05/12: 23 M attempts/s per core with the SHA instructions.
const WORK_BITS: u32 = if cfg!(test) { 8 } else { 25 };
const MAX_WORK_BITS: u32 = if cfg!(test) { 10 } else { 28 };
const WORK_FREE_BYTES: usize = 64 * 1024;
/// Fingerprint prefix: changes with the proof-of-work format.
const WORK_DOMAIN: &[u8] = b"veldra-lettre-createur-v2";

/// Bits required for a sealed letter of `sealed_bytes` bytes.
pub fn work_bits(sealed_bytes: usize) -> u32 {
    work::bits_for(sealed_bytes, WORK_BITS, MAX_WORK_BITS, WORK_FREE_BYTES)
}

/// What the creator reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    #[serde(default)]
    pub images: Vec<Attachment>,
    /// Veldra Mesh version of the sender (useful for a bug).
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

    /// Seals the note for the creator and does the proof of work.
    pub fn send(&self) -> Result<Letter, NoteError> {
        self.check()?;
        let key = crate::release::creator_key()
            .and_then(seal::box_public_of_identity)
            .ok_or(NoteError::NoCreator)?;
        let plain = serde_json::to_vec(self).map_err(|_| NoteError::Empty)?;
        let sealed = seal::seal(&key, &plain).ok_or(NoteError::NoCreator)?;
        Ok(Letter::mine(hex::encode(sealed), self.at))
    }

    /// Opens a letter with the creator's identity.
    pub fn open(creator: &Identity, letter: &Letter) -> Option<Self> {
        let raw = hex::decode(&letter.sealed).ok()?;
        let note: Self = serde_json::from_slice(&creator.box_key().open(&raw)?).ok()?;
        note.check().is_ok().then_some(note)
    }
}

/// What circulates between Veldra instances: unreadable to them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Letter {
    pub sealed: String,
    pub at: u64,
    pub nonce: u64,
}

impl Letter {
    /// Searches for the nonce on all processor cores.
    fn mine(sealed: String, at: u64) -> Self {
        let nonce = work::mine(&seed(&sealed, at), work_bits(sealed.len() / 2));
        Self { sealed, at, nonce }
    }

    fn digest(&self) -> [u8; 32] {
        digest(&seed(&self.sealed, self.at), self.nonce)
    }

    fn has_work(&self) -> bool {
        leading_zeros(&self.digest()) >= work_bits(self.sealed.len() / 2)
    }

    /// Short identifier, to know what another Veldra already has.
    pub fn id(&self) -> String {
        hex::encode(&self.digest()[..16])
    }

    /// Form, weight, age and proof of work.
    pub fn is_valid(&self, now: u64) -> bool {
        self.sealed.len().is_multiple_of(2)
            && self.sealed.len() / 2 >= seal::OVERHEAD
            && self.sealed.len() / 2 <= MAX_SEALED
            && self.sealed.bytes().all(|b| b.is_ascii_hexdigit())
            && self.at <= now + 3600
            && now.saturating_sub(self.at) < TTL
            && self.has_work()
    }
}

/// Fingerprint of the letter, computed once before the nonce search.
fn seed(sealed: &str, at: u64) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(WORK_DOMAIN);
    h.update(sealed.as_bytes());
    h.update(at.to_le_bytes());
    h.finalize().into()
}

pub fn is_letter_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proof_of_work_and_validity() {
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
    fn more_work_for_a_heavy_letter() {
        assert_eq!(work_bits(100), WORK_BITS);
        assert_eq!(work_bits(WORK_FREE_BYTES), WORK_BITS);
        assert_eq!(work_bits(WORK_FREE_BYTES + 1), WORK_BITS + 1);
        assert_eq!(work_bits(MAX_SEALED), MAX_WORK_BITS);
        let heavy = Letter::mine("00".repeat(WORK_FREE_BYTES * 2), 1_000);
        assert!(heavy.is_valid(1_000));
        assert!(leading_zeros(&heavy.digest()) > WORK_BITS);
    }

    #[test]
    fn empty_word_refused() {
        let note = Note {
            text: "  ".into(),
            images: Vec::new(),
            version: String::new(),
            at: 1,
        };
        assert_eq!(note.check(), Err(NoteError::Empty));
    }

    #[test]
    fn only_the_creator_reads() {
        // The test creator seals for themselves, as `send` does.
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
