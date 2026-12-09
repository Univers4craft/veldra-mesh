//! Paquets de la Boutique : les octets d'un fond, vérifiés par leur
//! signature binaire (jamais de SVG ni de HTML) ou, pour une scène, par un
//! JSON strict.

use serde::{Deserialize, Serialize};

use super::{Form, SCENES};

/// Type d'un fichier d'après ses premiers octets, parmi ceux de la Boutique.
pub fn sniff(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        Some("video/webm")
    } else if bytes.len() >= 8 && &bytes[4..8] == b"ftyp" {
        Some("video/mp4")
    } else {
        None
    }
}

/// Scène animée intégrée : le contenu d'un paquet `scene`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    pub scene: String,
    pub colors: Vec<String>,
    pub speed: f64,
}

impl Scene {
    pub fn parse(bytes: &[u8]) -> Result<Self, &'static str> {
        let scene: Scene = serde_json::from_slice(bytes).map_err(|_| "scène illisible")?;
        let color_ok = |c: &String| {
            c.len() == 7 && c.starts_with('#') && c[1..].bytes().all(|b| b.is_ascii_hexdigit())
        };
        if !SCENES.contains(&scene.scene.as_str()) {
            return Err("scène inconnue");
        }
        if scene.colors.len() != 5 || !scene.colors.iter().all(color_ok) {
            return Err("couleurs de la scène invalides");
        }
        if !(0.25..=3.0).contains(&scene.speed) {
            return Err("vitesse de la scène invalide");
        }
        Ok(scene)
    }
}

/// Vérifie qu'un paquet est bien du type annoncé (signature binaire, ou
/// scène valide) et qu'il respecte la taille de sa forme.
pub fn check_package(form: Form, mime: &str, bytes: &[u8]) -> Result<(), &'static str> {
    if bytes.is_empty() || bytes.len() as u64 > form.max_size() {
        return Err("taille du fichier refusée");
    }
    if !form.mimes().contains(&mime) {
        return Err("type de fichier refusé pour cette forme");
    }
    if form == Form::Scene {
        return Scene::parse(bytes).map(|_| ());
    }
    if form == Form::Plugin {
        return super::plugin::read_manifest(bytes).map(|_| ());
    }
    if sniff(bytes) == Some(mime) {
        Ok(())
    } else {
        Err("le contenu ne correspond pas au type annoncé")
    }
}
