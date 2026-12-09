//! Boutique : fonds d'écran et vitrines de logiciels publiés par les
//! utilisateurs de Veldra Mesh (voir docs/SHOP.md).
//!
//! Un article est signé par la clé de partage de son auteur, comme une
//! fiche. Son contenu, le paquet, voyage à part et se vérifie par son
//! SHA-256 puis par sa signature binaire (`check_package`) : un fond n'est
//! jamais du SVG ni du HTML, il n'exécute rien. Un logiciel n'est qu'une
//! vitrine (texte brut, captures, lien magnet) : rien ne s'y exécute.
//! Un plugin est une archive .zip (manifeste + pages) que l'interface fait
//! tourner dans une iframe isolée, avec les permissions qu'il déclare.

use serde::{Deserialize, Serialize};

use crate::identity::{verify_hex, Identity};

mod package;
pub mod plugin;
pub mod revocation;
pub mod zip;
pub use package::{check_package, sniff, Scene};

pub const MAX_NAME: usize = 60;
pub const MAX_DESCRIPTION: usize = 500;
pub const MAX_SOFTWARE_DESCRIPTION: usize = 2_000;
pub const MAX_TAGS: usize = 5;
pub const MAX_TAG: usize = 24;
pub const MAX_PUBLISHER_NAME: usize = 40;
pub const MAX_PREVIEW: usize = 120 * 1024;
pub const MAX_FILE: u64 = 25 * 1024 * 1024;
pub const MAX_SCENE: u64 = 4 * 1024;
pub const MAX_SCREENSHOT: u64 = 2 * 1024 * 1024;
pub const MAX_SCREENSHOTS: usize = 4;
pub const MAX_SOFTWARE_VERSION: usize = 32;
pub const MAX_MAGNET: usize = 8 * 1024;
pub const PLATFORMS: [&str; 5] = ["windows", "linux", "macos", "android", "autre"];
pub const SCENES: [&str; 4] = ["essaim", "pieces", "dht", "flux"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    Image,
    Gif,
    Video,
    Scene,
    #[serde(rename = "logiciel")]
    Software,
    Plugin,
}

impl Form {
    pub fn parse(value: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(value.to_owned())).ok()
    }

    /// Types MIME admis pour le paquet de cette forme.
    pub fn mimes(self) -> &'static [&'static str] {
        match self {
            Form::Image | Form::Software => &IMAGE_MIMES,
            Form::Gif => &["image/gif"],
            Form::Video => &["video/webm", "video/mp4"],
            Form::Scene => &["application/json"],
            Form::Plugin => &["application/zip"],
        }
    }

    /// Taille maximale du paquet.
    pub fn max_size(self) -> u64 {
        match self {
            Form::Scene => MAX_SCENE,
            Form::Software => MAX_SCREENSHOT,
            Form::Plugin => plugin::MAX_PLUGIN,
            _ => MAX_FILE,
        }
    }
}

const IMAGE_MIMES: [&str; 3] = ["image/png", "image/jpeg", "image/webp"];

/// Types qu'un fichier de la Boutique peut avoir une fois servi à la page.
pub const SERVABLE_MIMES: [&str; 6] = [
    "image/png",
    "image/jpeg",
    "image/webp",
    "image/gif",
    "video/webm",
    "video/mp4",
];

fn is_empty_str(s: &str) -> bool {
    s.is_empty()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemBody {
    pub id: String,
    pub form: Form,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub version: u32,
    pub package_sha256: String,
    pub package_size: u64,
    pub mime: String,
    pub preview_hex: String,
    pub publisher: String,
    pub publisher_name: String,
    pub published_at: u64,
    /// Plugin seulement : permissions demandées (celles du manifeste).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Logiciel seulement : lien magnet du contenu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub magnet: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub platforms: Vec<String>,
    #[serde(default, skip_serializing_if = "is_empty_str")]
    pub software_version: String,
    /// Empreinte du fichier principal, affichée pour vérification.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_sha256: Option<String>,
    /// SHA-256 des captures d'écran (paquets image).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub screenshots: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    #[serde(flatten)]
    pub body: ItemBody,
    pub signature: String,
}

/// Identifiant d'un nouvel article : 16 octets au hasard, en hexadécimal.
pub fn new_id() -> String {
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

pub fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn text_ok(s: &str, max_chars: usize) -> bool {
    s.chars().count() <= max_chars && !s.chars().any(char::is_control)
}

impl ItemBody {
    pub fn sign(self, identity: &Identity) -> Result<Item, &'static str> {
        self.validate()?;
        let bytes = serde_json::to_vec(&self).map_err(|_| "article illisible")?;
        Ok(Item {
            signature: hex::encode(identity.sign(&bytes).to_bytes()),
            body: self,
        })
    }

    pub fn validate(&self) -> Result<(), &'static str> {
        if !is_hex(&self.id, 32) {
            return Err("identifiant invalide");
        }
        let name = self.name.trim();
        if name.is_empty() || name != self.name || !text_ok(name, MAX_NAME) {
            return Err("nom invalide");
        }
        let max_description = match self.form {
            Form::Software => MAX_SOFTWARE_DESCRIPTION,
            _ => MAX_DESCRIPTION,
        };
        if self.description.len() > max_description
            || self
                .description
                .chars()
                .any(|c| c.is_control() && !matches!(c, '\n' | '\t'))
        {
            return Err("description trop longue ou invalide");
        }
        if self.tags.len() > MAX_TAGS
            || self
                .tags
                .iter()
                .any(|t| t.trim().is_empty() || !text_ok(t, MAX_TAG))
        {
            return Err("mots-clés invalides");
        }
        if self.version == 0 {
            return Err("version invalide");
        }
        if !is_hex(&self.publisher, 64) || !text_ok(&self.publisher_name, MAX_PUBLISHER_NAME) {
            return Err("auteur invalide");
        }
        let preview = hex::decode(&self.preview_hex).map_err(|_| "vignette invalide")?;
        if preview.len() > MAX_PREVIEW
            || !matches!(sniff(&preview), Some("image/jpeg" | "image/webp"))
        {
            return Err("vignette invalide");
        }
        self.validate_package()?;
        self.validate_software()
    }

    fn validate_package(&self) -> Result<(), &'static str> {
        if self.form == Form::Software && self.screenshots.is_empty() {
            return if self.package_sha256.is_empty()
                && self.package_size == 0
                && self.mime.is_empty()
            {
                Ok(())
            } else {
                Err("paquet inattendu")
            };
        }
        if self.form == Form::Software && self.screenshots.first() != Some(&self.package_sha256) {
            return Err("paquet différent de la première capture");
        }
        if !is_hex(&self.package_sha256, 64) {
            return Err("empreinte du paquet invalide");
        }
        if self.package_size == 0 || self.package_size > self.form.max_size() {
            return Err("paquet trop lourd");
        }
        if !self.form.mimes().contains(&self.mime.as_str()) {
            return Err("type de fichier refusé pour cette forme");
        }
        Ok(())
    }

    fn validate_software(&self) -> Result<(), &'static str> {
        if self.form == Form::Plugin {
            return self.validate_plugin();
        }
        if !self.permissions.is_empty() {
            return Err("champs réservés aux plugins");
        }
        if self.form != Form::Software {
            let extra = self.magnet.is_some()
                || !self.platforms.is_empty()
                || !self.software_version.is_empty()
                || self.content_sha256.is_some()
                || !self.screenshots.is_empty();
            return if extra {
                Err("champs réservés aux logiciels")
            } else {
                Ok(())
            };
        }
        let magnet_ok = self
            .magnet
            .as_ref()
            .is_some_and(|m| m.starts_with("magnet:?xt=urn:btih:") && m.len() <= MAX_MAGNET);
        if !magnet_ok {
            return Err("lien magnet invalide");
        }
        let mut platforms = self.platforms.clone();
        platforms.sort();
        platforms.dedup();
        if platforms.len() != self.platforms.len()
            || self
                .platforms
                .iter()
                .any(|p| !PLATFORMS.contains(&p.as_str()))
        {
            return Err("plateformes invalides");
        }
        if !text_ok(&self.software_version, MAX_SOFTWARE_VERSION) {
            return Err("numéro de version invalide");
        }
        if self.content_sha256.as_ref().is_some_and(|h| !is_hex(h, 64)) {
            return Err("empreinte du fichier invalide");
        }
        if self.screenshots.len() > MAX_SCREENSHOTS
            || self.screenshots.iter().any(|h| !is_hex(h, 64))
        {
            return Err("captures invalides");
        }
        Ok(())
    }
}

impl ItemBody {
    /// Un plugin : version du manifeste et permissions, rien d'autre.
    fn validate_plugin(&self) -> Result<(), &'static str> {
        let extra = self.magnet.is_some()
            || !self.platforms.is_empty()
            || self.content_sha256.is_some()
            || !self.screenshots.is_empty();
        if extra {
            return Err("champs réservés aux logiciels");
        }
        let version_ok = (1..=MAX_SOFTWARE_VERSION).contains(&self.software_version.len())
            && !self
                .software_version
                .chars()
                .any(|c| c.is_control() || c.is_whitespace());
        if !version_ok {
            return Err("numéro de version invalide");
        }
        let mut perms = self.permissions.clone();
        perms.sort();
        perms.dedup();
        if perms.len() != self.permissions.len()
            || self
                .permissions
                .iter()
                .any(|p| !plugin::PERMISSIONS.contains(&p.as_str()))
        {
            return Err("permissions invalides");
        }
        Ok(())
    }

    /// L'archive reçue est bien celle que l'article annonce : même version
    /// et mêmes permissions que son manifeste.
    pub fn matches_plugin(&self, manifest: &plugin::Manifest) -> bool {
        self.form == Form::Plugin
            && manifest.version == self.software_version
            && manifest.permissions == self.permissions
    }
}

impl Item {
    /// Forme et signature : à appeler sur tout article reçu.
    pub fn verify(&self) -> bool {
        self.body.validate().is_ok()
            && serde_json::to_vec(&self.body)
                .is_ok_and(|b| verify_hex(&self.body.publisher, &b, &self.signature))
    }
}

#[cfg(test)]
mod tests;
