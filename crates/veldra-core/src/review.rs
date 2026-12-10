//! Rating and review of a catalogue listing.
//!
//! Anyone can give a rating (1 to 5 stars) and a short review of a
//! torrent in the catalogue: picture quality, version, subtitles...
//! The review is signed by its author's share key and travels from Veldra
//! to Veldra like listings. It targets the torrent (fingerprint "btih") when
//! the listing has one, otherwise the listing itself: a review thus follows the same
//! torrent published by several people, or a remade listing.
//!
//! An author has only one review per torrent; the most recent replaces the old one.
//! Withdrawing one's review means publishing a review without a rating (`rating` = 0) and without
//! text, so that the withdrawal also propagates.

use serde::{Deserialize, Serialize};

pub const REVIEW_VERSION: u32 = 1;
/// Maximum length of the text of a review, in characters.
pub const MAX_TEXT: usize = 1000;
pub const MAX_NAME: usize = 40;

/// Content of a review, before signing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewBody {
    pub version: u32,
    /// Fingerprint of the torrent (40 lowercase hexadecimal characters) or,
    /// for a listing without a torrent, identifier of the listing (32 characters).
    pub target: String,
    /// 1 to 5 stars; 0 = withdrawn review.
    pub rating: u8,
    #[serde(default)]
    pub text: String,
    /// Share key of the author (64 hexadecimal characters).
    pub author: String,
    pub author_name: String,
    pub written_at: u64,
}

/// Review signed by its author.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Review {
    #[serde(flatten)]
    pub body: ReviewBody,
    pub signature: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    #[error("Version d'avis non prise en charge.")]
    Version,
    #[error("Choisissez une note de 1 à 5 étoiles.")]
    Rating,
    #[error("Avis trop long (1000 caractères au plus).")]
    Text,
    #[error("Avis invalide.")]
    Invalid,
    #[error("Signature invalide.")]
    Signature,
}

fn lower_hex(s: &str) -> bool {
    s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A valid target: torrent fingerprint or listing identifier.
pub fn is_target(target: &str) -> bool {
    matches!(target.len(), 32 | 40) && lower_hex(target)
}

/// Cleaned review text: without control characters (except line
/// breaks), without extra spaces, at most three consecutive blank lines.
pub fn clean_text(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .collect();
    let mut out = String::new();
    let mut blank = 0;
    for line in kept.trim().lines() {
        let line = line.trim_end();
        blank = if line.is_empty() { blank + 1 } else { 0 };
        if blank > 1 {
            continue;
        }
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(line);
    }
    out
}

impl ReviewBody {
    pub fn validate(&self) -> Result<(), ReviewError> {
        if self.version != REVIEW_VERSION {
            return Err(ReviewError::Version);
        }
        if self.rating > 5 || (self.rating == 0 && !self.text.is_empty()) {
            return Err(ReviewError::Rating);
        }
        if self.text.chars().count() > MAX_TEXT || self.text != clean_text(&self.text) {
            return Err(ReviewError::Text);
        }
        let name = self.author_name.trim();
        let ok = is_target(&self.target)
            && self.author.len() == 64
            && lower_hex(&self.author)
            && !name.is_empty()
            && name == self.author_name
            && name.chars().count() <= MAX_NAME
            && !name.chars().any(char::is_control);
        if !ok {
            return Err(ReviewError::Invalid);
        }
        Ok(())
    }

    /// A withdrawal rather than a review.
    pub fn is_withdrawal(&self) -> bool {
        self.rating == 0
    }

    fn signed_bytes(&self) -> Vec<u8> {
        // Distinct prefix: a listing or complement signature cannot
        // serve as a review signature, and conversely.
        let mut bytes = b"veldra-avis:".to_vec();
        bytes.extend(serde_json::to_vec(self).expect("a review always serializes"));
        bytes
    }

    pub fn sign(self, identity: &crate::Identity) -> Result<Review, ReviewError> {
        self.validate()?;
        let signature = hex::encode(identity.sign(&self.signed_bytes()).to_bytes());
        Ok(Review {
            body: self,
            signature,
        })
    }
}

impl Review {
    /// Checks the form and the signature. To be called on every received review.
    pub fn verify(&self) -> Result<(), ReviewError> {
        self.body.validate()?;
        crate::identity::verify_hex(
            &self.body.author,
            &self.body.signed_bytes(),
            &self.signature,
        )
        .then_some(())
        .ok_or(ReviewError::Signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;

    fn body(id: &Identity, rating: u8, text: &str) -> ReviewBody {
        ReviewBody {
            version: REVIEW_VERSION,
            target: "ab".repeat(20),
            rating,
            text: text.into(),
            author: id.public_key_hex(),
            author_name: "alice".into(),
            written_at: 1,
        }
    }

    #[test]
    fn review_signed_and_verified() {
        let id = Identity::generate();
        let review = body(&id, 4, "Belle image, sous-titres FR.")
            .sign(&id)
            .unwrap();
        assert_eq!(review.verify(), Ok(()));
        let mut forged = review.clone();
        forged.body.rating = 1;
        assert_eq!(forged.verify(), Err(ReviewError::Signature));
        // Withdrawal: no rating or text.
        assert!(body(&id, 0, "").sign(&id).unwrap().body.is_withdrawal());
        assert_eq!(body(&id, 0, "x").sign(&id), Err(ReviewError::Rating));
        assert_eq!(body(&id, 6, "").sign(&id), Err(ReviewError::Rating));
        let long = "a".repeat(MAX_TEXT + 1);
        assert_eq!(body(&id, 3, &long).sign(&id), Err(ReviewError::Text));
        let mut bad = body(&id, 3, "");
        bad.target = "AB".repeat(20);
        assert_eq!(bad.sign(&id), Err(ReviewError::Invalid));
        // Signed by a key other than the author's.
        let other = Identity::generate();
        let stolen = body(&id, 5, "").sign(&other).unwrap();
        assert_eq!(stolen.verify(), Err(ReviewError::Signature));
    }

    #[test]
    fn cleaned_text() {
        assert_eq!(clean_text("  a\u{7}b \n\n\n\nc  "), "ab\n\nc");
        assert!(is_target(&"0".repeat(32)));
        assert!(!is_target(&"0".repeat(33)));
    }
}
