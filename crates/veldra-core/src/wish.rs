//! Demandes de films et de séries : un utilisateur demande une œuvre qu'il
//! ne trouve pas (choisie sur TMDB). La demande est signée par sa clé et
//! passe de Veldra en Veldra ; quiconque a l'œuvre peut la partager. Dès
//! qu'une fiche de cette œuvre arrive dans son catalogue, le demandeur est
//! prévenu par son propre logiciel.

use serde::{Deserialize, Serialize};

use crate::identity::{verify_hex, Identity};

pub const MAX_TITLE: usize = 200;
pub const MAX_NAME: usize = 40;
/// Petite affiche (TMDB, largeur 92) : quelques kilo-octets.
pub const MAX_POSTER_BYTES: usize = 24 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WishBody {
    /// « movie » ou « tv ».
    pub kind: String,
    pub tmdb: u64,
    pub title: String,
    pub year: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster_hex: Option<String>,
    pub requester: String,
    pub requester_name: String,
    pub requested_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wish {
    #[serde(flatten)]
    pub body: WishBody,
    pub signature: String,
}

impl WishBody {
    pub fn sign(self, identity: &Identity) -> Result<Wish, &'static str> {
        self.validate()?;
        let bytes = serde_json::to_vec(&self).map_err(|_| "demande illisible")?;
        Ok(Wish {
            signature: hex::encode(identity.sign(&bytes).to_bytes()),
            body: self,
        })
    }

    fn validate(&self) -> Result<(), &'static str> {
        if !matches!(self.kind.as_str(), "movie" | "tv") || self.tmdb == 0 {
            return Err("œuvre inconnue");
        }
        let title = self.title.trim();
        if title.is_empty() || title.chars().count() > MAX_TITLE {
            return Err("titre invalide");
        }
        if self.requester_name.chars().count() > MAX_NAME {
            return Err("pseudo trop long");
        }
        if let Some(poster) = &self.poster_hex {
            let bytes = hex::decode(poster).map_err(|_| "affiche invalide")?;
            let image = bytes.starts_with(&[0xFF, 0xD8, 0xFF]) || bytes.starts_with(b"\x89PNG");
            if bytes.len() > MAX_POSTER_BYTES || !image {
                return Err("affiche invalide");
            }
        }
        Ok(())
    }

    /// Œuvre au format du catalogue : « tv:1403 », « movie:603 ».
    pub fn work(&self) -> String {
        format!("{}:{}", self.kind, self.tmdb)
    }
}

impl Wish {
    /// Forme et signature : à appeler sur toute demande reçue.
    pub fn verify(&self) -> bool {
        self.body.validate().is_ok()
            && serde_json::to_vec(&self.body)
                .is_ok_and(|b| verify_hex(&self.body.requester, &b, &self.signature))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(id: &Identity) -> WishBody {
        WishBody {
            kind: "movie".into(),
            tmdb: 603,
            title: "Matrix".into(),
            year: Some(1999),
            poster_hex: None,
            requester: id.public_key_hex(),
            requester_name: "alice".into(),
            requested_at: 1,
        }
    }

    #[test]
    fn request_signed_and_verified() {
        let id = Identity::generate();
        let wish = body(&id).sign(&id).unwrap();
        assert!(wish.verify());
        assert_eq!(wish.body.work(), "movie:603");
        let mut forged = wish.clone();
        forged.body.title = "Autre".into();
        assert!(!forged.verify());
        let mut bad = body(&id);
        bad.kind = "jeu".into();
        assert!(bad.sign(&id).is_err());
        let mut script = body(&id);
        script.poster_hex = Some(hex::encode(b"<svg onload=x>"));
        assert!(script.sign(&id).is_err());
    }
}
