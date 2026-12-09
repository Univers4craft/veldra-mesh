//! Note et avis sur une fiche du catalogue.
//!
//! Chacun peut donner une note (1 à 5 étoiles) et un petit avis sur un
//! torrent du catalogue : qualité de l'image, version, sous-titres…
//! L'avis est signé par la clé de partage de son auteur et passe de Veldra
//! en Veldra comme les fiches. Il vise le torrent (empreinte « btih ») quand
//! la fiche en a un, sinon la fiche elle-même : un avis suit ainsi le même
//! torrent publié par plusieurs personnes, ou une fiche refaite.
//!
//! Un auteur n'a qu'un avis par torrent ; le plus récent remplace l'ancien.
//! Retirer son avis, c'est publier un avis sans note (`rating` = 0) et sans
//! texte, pour que le retrait se propage aussi.

use serde::{Deserialize, Serialize};

pub const REVIEW_VERSION: u32 = 1;
/// Longueur maximale du texte d'un avis, en caractères.
pub const MAX_TEXT: usize = 1000;
pub const MAX_NAME: usize = 40;

/// Contenu d'un avis, avant signature.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReviewBody {
    pub version: u32,
    /// Empreinte du torrent (40 caractères hexadécimaux, en minuscules) ou,
    /// pour une fiche sans torrent, identifiant de la fiche (32 caractères).
    pub target: String,
    /// 1 à 5 étoiles ; 0 = avis retiré.
    pub rating: u8,
    #[serde(default)]
    pub text: String,
    /// Clé de partage de l'auteur (64 caractères hexadécimaux).
    pub author: String,
    pub author_name: String,
    pub written_at: u64,
}

/// Avis signé par son auteur.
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

/// Une cible valide : empreinte de torrent ou identifiant de fiche.
pub fn is_target(target: &str) -> bool {
    matches!(target.len(), 32 | 40) && lower_hex(target)
}

/// Texte d'avis nettoyé : sans caractères de contrôle (sauf retour à la
/// ligne), sans espaces en trop, trois lignes vides de suite au plus.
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

    /// Un retrait plutôt qu'un avis.
    pub fn is_withdrawal(&self) -> bool {
        self.rating == 0
    }

    fn signed_bytes(&self) -> Vec<u8> {
        // Préfixe distinct : une signature de fiche ou de complément ne peut
        // pas servir de signature d'avis, et inversement.
        let mut bytes = b"veldra-avis:".to_vec();
        bytes.extend(serde_json::to_vec(self).expect("un avis se sérialise toujours"));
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
    /// Vérifie la forme et la signature. À appeler sur tout avis reçu.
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
        // Retrait : sans note ni texte.
        assert!(body(&id, 0, "").sign(&id).unwrap().body.is_withdrawal());
        assert_eq!(body(&id, 0, "x").sign(&id), Err(ReviewError::Rating));
        assert_eq!(body(&id, 6, "").sign(&id), Err(ReviewError::Rating));
        let long = "a".repeat(MAX_TEXT + 1);
        assert_eq!(body(&id, 3, &long).sign(&id), Err(ReviewError::Text));
        let mut bad = body(&id, 3, "");
        bad.target = "AB".repeat(20);
        assert_eq!(bad.sign(&id), Err(ReviewError::Invalid));
        // Signé par une autre clé que celle de l'auteur.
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
