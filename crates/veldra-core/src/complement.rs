//! TMDB complement of a listing published by someone else.
//!
//! One cannot re-sign another publisher's listing. When this PC finds
//! the work on TMDB, it therefore publishes a separate complement, signed by its
//! share key, which designates the listing by its identifier. Peers receive it
//! through the same path as listings, verify it, and display it with the
//! listing without redoing the search. It contains only public
//! TMDB information: never an API key or personal data.

use serde::{Deserialize, Serialize};

use crate::listing::{MAX_DESCRIPTION, MAX_IMAGE_BYTES, MAX_TAG, MAX_TAGS, MAX_TITLE};

pub const COMPLEMENT_VERSION: u32 = 1;
const MAX_LANGUAGE: usize = 8;

/// Content of a complement, before signing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComplementBody {
    pub version: u32,
    /// Identifier of the completed listing (see `Fiche::id`).
    #[serde(rename = "fiche")]
    pub listing: String,
    /// TMDB identifier of the work.
    pub tmdb: u64,
    /// "movie" or "tv".
    pub kind: String,
    #[serde(default)]
    pub original_title: String,
    /// Original language code ("en", "fr"...).
    #[serde(default)]
    pub original_language: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u16>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<u32>,
    #[serde(default)]
    pub overview: String,
    /// Poster, in base 16, delivered with the complement (never a link).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_hex: Option<String>,
    pub publisher: String,
    pub published_at: u64,
}

/// Complement signed by its publisher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Complement {
    #[serde(flatten)]
    pub body: ComplementBody,
    pub signature: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum ComplementError {
    #[error("Version de complément non prise en charge.")]
    Version,
    #[error("Complément invalide.")]
    Invalid,
    #[error("Image trop lourde.")]
    Image,
    #[error("Signature invalide.")]
    Signature,
}

impl ComplementBody {
    pub fn validate(&self) -> Result<(), ComplementError> {
        if self.version != COMPLEMENT_VERSION {
            return Err(ComplementError::Version);
        }
        let len = |s: &str| s.chars().count();
        let hex = |s: &str| s.chars().all(|c| c.is_ascii_hexdigit());
        let ok = self.listing.len() == 32
            && hex(&self.listing)
            && self.tmdb > 0
            && matches!(self.kind.as_str(), "movie" | "tv")
            && len(&self.original_title) <= MAX_TITLE
            && self.original_language.len() <= MAX_LANGUAGE
            && self
                .original_language
                .chars()
                .all(|c| c.is_ascii_alphabetic() || c == '-')
            && self.genres.len() <= MAX_TAGS
            && self.genres.iter().all(|g| len(g) <= MAX_TAG)
            && len(&self.overview) <= MAX_DESCRIPTION
            && self.runtime.map_or(true, |m| m <= 100_000)
            && self.publisher.len() == 64
            && hex(&self.publisher);
        if !ok {
            return Err(ComplementError::Invalid);
        }
        if self
            .image_hex
            .as_ref()
            .is_some_and(|h| h.len() / 2 > MAX_IMAGE_BYTES || !hex(h))
        {
            return Err(ComplementError::Image);
        }
        Ok(())
    }

    fn signed_bytes(&self) -> Vec<u8> {
        // Distinct prefix: a listing signature cannot serve as a
        // complement signature, and conversely.
        let mut bytes = b"veldra-complement:".to_vec();
        bytes.extend(serde_json::to_vec(self).expect("a complement always serializes"));
        bytes
    }

    pub fn sign(self, identity: &crate::Identity) -> Result<Complement, ComplementError> {
        self.validate()?;
        let signature = hex::encode(identity.sign(&self.signed_bytes()).to_bytes());
        Ok(Complement {
            body: self,
            signature,
        })
    }
}

impl Complement {
    /// Checks the form and the signature. To be called on every received complement.
    pub fn verify(&self) -> Result<(), ComplementError> {
        self.body.validate()?;
        crate::identity::verify_hex(
            &self.body.publisher,
            &self.body.signed_bytes(),
            &self.signature,
        )
        .then_some(())
        .ok_or(ComplementError::Signature)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Identity;

    fn body(id: &Identity) -> ComplementBody {
        ComplementBody {
            version: COMPLEMENT_VERSION,
            listing: "0123456789abcdef0123456789abcdef".into(),
            tmdb: 603,
            kind: "movie".into(),
            original_title: "The Matrix".into(),
            original_language: "en".into(),
            year: Some(1999),
            genres: vec!["Action".into(), "Science-Fiction".into()],
            runtime: Some(136),
            overview: "Un pirate découvre la vérité.".into(),
            image_hex: Some("ffd8ff".into()),
            publisher: id.public_key_hex(),
            published_at: 1,
        }
    }

    #[test]
    fn signed_and_verified() {
        let id = Identity::generate();
        let c = body(&id).sign(&id).unwrap();
        assert_eq!(c.verify(), Ok(()));
        let json = serde_json::to_string(&c).unwrap();
        let back: Complement = serde_json::from_str(&json).unwrap();
        assert_eq!(back.verify(), Ok(()));
    }

    #[test]
    fn refuses_a_modification() {
        let id = Identity::generate();
        let mut c = body(&id).sign(&id).unwrap();
        c.body.overview = "Autre chose.".into();
        assert_eq!(c.verify(), Err(ComplementError::Signature));
        let mut c = body(&id).sign(&id).unwrap();
        c.body.publisher = Identity::generate().public_key_hex();
        assert_eq!(c.verify(), Err(ComplementError::Signature));
    }

    #[test]
    fn bounds_respected() {
        let id = Identity::generate();
        let too_long = ComplementBody {
            overview: "x".repeat(MAX_DESCRIPTION + 1),
            ..body(&id)
        };
        assert!(too_long.sign(&id).is_err());
        let big_image = ComplementBody {
            image_hex: Some("ab".repeat(MAX_IMAGE_BYTES + 1)),
            ..body(&id)
        };
        assert_eq!(big_image.validate(), Err(ComplementError::Image));
        let bad_target = ComplementBody {
            listing: "pas-un-identifiant".into(),
            ..body(&id)
        };
        assert_eq!(bad_target.validate(), Err(ComplementError::Invalid));
        let bad_kind = ComplementBody {
            kind: "person".into(),
            ..body(&id)
        };
        assert_eq!(bad_kind.validate(), Err(ComplementError::Invalid));
    }
}
