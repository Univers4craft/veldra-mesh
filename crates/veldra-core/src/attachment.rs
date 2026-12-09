//! Pièces jointes du chat et des messages privés : un fichier .torrent ou une
//! image, transportés dans le message lui-même, donc chiffrés avec lui.
//!
//! La signature du message couvre l'empreinte SHA-256 du fichier, pas ses
//! octets : un service peut retirer les octets d'un vieux message pour
//! économiser la mémoire sans casser la signature, et quiconque reçoit les
//! octets vérifie qu'ils correspondent à l'empreinte signée.

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Images recompressées par l'application avant l'envoi (WebP ou JPEG).
pub const MAX_IMAGE: usize = 400 * 1024;
pub const MAX_TORRENT: usize = 512 * 1024;
pub const MAX_NAME: usize = 120;

const IMAGE_TYPES: [&str; 3] = ["image/webp", "image/jpeg", "image/png"];
const TORRENT_TYPE: &str = "application/x-bittorrent";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AttachmentError {
    #[error("Seuls les fichiers .torrent et les images (WebP, JPEG, PNG) peuvent être joints.")]
    Kind,
    #[error("Fichier trop lourd (500 Ko au plus pour un .torrent, 400 Ko pour une image).")]
    TooLarge,
    #[error("Fichier vide ou illisible.")]
    Invalid,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    /// « image » ou « torrent ».
    pub kind: String,
    pub mime: String,
    pub name: String,
    pub size: u64,
    pub sha256: String,
    /// Octets en base 64 ; absents si un service les a retirés.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<String>,
}

impl Attachment {
    pub fn new(name: &str, mime: &str, bytes: &[u8]) -> Result<Self, AttachmentError> {
        let kind = kind_of(mime).ok_or(AttachmentError::Kind)?;
        if bytes.is_empty() || !content_matches(mime, bytes) {
            return Err(AttachmentError::Invalid);
        }
        if bytes.len() > max_size(kind) {
            return Err(AttachmentError::TooLarge);
        }
        let a = Self {
            kind: kind.to_owned(),
            mime: mime.to_owned(),
            name: clean_name(name, kind),
            size: bytes.len() as u64,
            sha256: hex::encode(Sha256::digest(bytes)),
            data: Some(B64.encode(bytes)),
        };
        Ok(a)
    }

    /// Ce que couvre la signature du message : tout sauf les octets.
    pub fn signed(&self) -> (&str, &str, &str, u64, &str) {
        (&self.kind, &self.mime, &self.name, self.size, &self.sha256)
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        B64.decode(self.data.as_ref()?).ok()
    }

    /// Forme, taille et, si les octets sont là, concordance avec l'empreinte.
    pub fn is_valid(&self) -> bool {
        let Some(kind) = kind_of(&self.mime) else {
            return false;
        };
        let meta_ok = kind == self.kind
            && self.size > 0
            && self.size as usize <= max_size(kind)
            && self.name == clean_name(&self.name, kind)
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit());
        meta_ok
            && match &self.data {
                None => true,
                Some(_) => self.bytes().is_some_and(|b| {
                    b.len() as u64 == self.size
                        && hex::encode(Sha256::digest(&b)) == self.sha256
                        && content_matches(&self.mime, &b)
                }),
            }
    }

    /// Poids en mémoire des octets transportés.
    pub fn carried(&self) -> usize {
        self.data.as_ref().map_or(0, String::len)
    }
}

fn kind_of(mime: &str) -> Option<&'static str> {
    if IMAGE_TYPES.contains(&mime) {
        Some("image")
    } else if mime == TORRENT_TYPE {
        Some("torrent")
    } else {
        None
    }
}

fn max_size(kind: &str) -> usize {
    if kind == "image" {
        MAX_IMAGE
    } else {
        MAX_TORRENT
    }
}

/// Le contenu doit être ce qu'il prétend : signature d'image connue, ou
/// dictionnaire bencode qui contient « info ».
fn content_matches(mime: &str, b: &[u8]) -> bool {
    match mime {
        "image/png" => b.starts_with(b"\x89PNG\r\n\x1a\n"),
        "image/jpeg" => b.starts_with(&[0xFF, 0xD8, 0xFF]),
        "image/webp" => b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP",
        TORRENT_TYPE => b.starts_with(b"d") && b.windows(6).any(|w| w == b"4:info"),
        _ => false,
    }
}

/// Nom affiché : sans chemin ni caractère de contrôle, court, avec la bonne
/// extension pour un .torrent.
fn clean_name(name: &str, kind: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut clean: String = base
        .chars()
        .filter(|c| !c.is_control())
        .take(MAX_NAME)
        .collect::<String>()
        .trim()
        .to_owned();
    if kind == "torrent" && !clean.to_lowercase().ends_with(".torrent") {
        let room = MAX_NAME - ".torrent".len();
        clean = clean.chars().take(room).collect::<String>() + ".torrent";
    }
    if clean.is_empty() || clean == ".torrent" {
        clean = if kind == "torrent" {
            "fichier.torrent"
        } else {
            "image"
        }
        .to_owned();
    }
    clean
}

#[cfg(test)]
mod tests {
    use super::*;

    const TORRENT: &[u8] = b"d8:announce3:udp4:infod4:name1:xee";

    #[test]
    fn torrent_et_image() {
        let t = Attachment::new("../../Film.torrent", TORRENT_TYPE, TORRENT).unwrap();
        assert_eq!(t.name, "Film.torrent");
        assert!(t.is_valid());
        assert_eq!(t.bytes().unwrap(), TORRENT);
        let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0u8; 20]].concat();
        let i = Attachment::new("photo.png", "image/png", &png).unwrap();
        assert!(i.is_valid());
    }

    #[test]
    fn refusals() {
        assert_eq!(
            Attachment::new("x.svg", "image/svg+xml", b"<svg>"),
            Err(AttachmentError::Kind)
        );
        assert_eq!(
            Attachment::new("x.png", "image/png", b"pas une image"),
            Err(AttachmentError::Invalid)
        );
        let big = [b"\xFF\xD8\xFF".as_slice(), &vec![0u8; MAX_IMAGE]].concat();
        assert_eq!(
            Attachment::new("x.jpg", "image/jpeg", &big),
            Err(AttachmentError::TooLarge)
        );
    }

    #[test]
    fn bytes_removed_or_replaced() {
        let mut t = Attachment::new("a.torrent", TORRENT_TYPE, TORRENT).unwrap();
        let mut stripped = t.clone();
        stripped.data = None;
        assert!(stripped.is_valid());
        t.data = Some(B64.encode(b"d4:infod4:name1:yee"));
        assert!(!t.is_valid());
    }
}
