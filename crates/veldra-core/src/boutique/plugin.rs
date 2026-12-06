//! Plugins de la Boutique : une archive .zip qui contient `manifest.json`
//! et au moins une page HTML (voir docs/PLUGINS.md).
//!
//! Le plugin tourne dans une iframe isolée de l'interface et ne parle à
//! Veldra Mesh que par messages, selon les permissions de son manifeste.
//! Ici, on vérifie seulement la forme : archive saine, manifeste strict,
//! fichiers de types connus.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::zip::{path_ok, Archive};

/// Poids maximal de l'archive d'un plugin.
pub const MAX_PLUGIN: u64 = 8 * 1024 * 1024;
pub const MANIFEST: &str = "manifest.json";
pub const MAX_MANIFEST: u64 = 16 * 1024;
pub const MAX_TITLE: usize = 30;

/// Permissions qu'un plugin peut demander.
pub const PERMISSIONS: [&str; 9] = [
    "menu",      // une page dans le menu de gauche
    "home",      // une appli sur l'accueil
    "theme",     // couleurs et arrondis du logiciel
    "notify",    // petits messages en bas de l'écran
    "storage",   // ses propres réglages, gardés sur ce PC
    "catalogue", // lire le catalogue et ouvrir une fiche
    "downloads", // voir les téléchargements, en proposer un (confirmé)
    "shares",    // voir l'état de Mes partages (jamais les chemins)
    "internet",  // parler à des sites en https
];

/// Rubriques du menu où une page peut se placer.
pub const SECTIONS: [&str; 3] = ["discover", "files", "community"];

/// Variables de l'apparence qu'un plugin `theme` peut changer.
pub const THEME_VARS: [&str; 12] = [
    "--color-primary",
    "--color-accent",
    "--color-background",
    "--color-surface",
    "--color-surface-raised",
    "--color-border",
    "--color-text",
    "--color-text-muted",
    "--radius-sm",
    "--radius-md",
    "--radius-lg",
    "--font-size-base",
];

/// Extensions admises dans l'archive, avec le type servi à l'iframe.
pub const FILE_TYPES: [(&str, &str); 21] = [
    ("html", "text/html; charset=utf-8"),
    ("htm", "text/html; charset=utf-8"),
    ("js", "text/javascript; charset=utf-8"),
    ("mjs", "text/javascript; charset=utf-8"),
    ("css", "text/css; charset=utf-8"),
    ("json", "application/json"),
    ("txt", "text/plain; charset=utf-8"),
    ("md", "text/plain; charset=utf-8"),
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("webp", "image/webp"),
    ("gif", "image/gif"),
    ("svg", "image/svg+xml"),
    ("woff", "font/woff"),
    ("woff2", "font/woff2"),
    ("ttf", "font/ttf"),
    ("mp3", "audio/mpeg"),
    ("ogg", "audio/ogg"),
    ("webm", "video/webm"),
    ("mp4", "video/mp4"),
];

/// Type servi pour un chemin de l'archive, d'après son extension.
pub fn file_type(path: &str) -> Option<&'static str> {
    let ext = path.rsplit_once('.')?.1.to_ascii_lowercase();
    FILE_TYPES.iter().find(|(e, _)| *e == ext).map(|(_, m)| *m)
}

fn is_html(path: &str) -> bool {
    file_type(path).is_some_and(|m| m.starts_with("text/html"))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuEntry {
    pub title: String,
    #[serde(default = "default_section")]
    pub section: String,
    /// Page affichée ; par défaut l'entrée du plugin.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

fn default_section() -> String {
    "files".into()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HomeApp {
    pub title: String,
    #[serde(default = "default_width")]
    pub width: u32,
    #[serde(default = "default_height")]
    pub height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
}

fn default_width() -> u32 {
    420
}

fn default_height() -> u32 {
    320
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub format: u32,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    #[serde(default = "default_entry")]
    pub entry: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menu: Option<MenuEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home: Option<HomeApp>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub theme: BTreeMap<String, String>,
}

fn default_entry() -> String {
    "index.html".into()
}

fn title_ok(s: &str) -> bool {
    let n = s.chars().count();
    s.trim() == s && (1..=MAX_TITLE).contains(&n) && !s.chars().any(char::is_control)
}

/// Valeur admise pour une variable de l'apparence : couleur `#rgb`,
/// `#rrggbb` ou `#rrggbbaa` ; longueur en `px` ou `rem` pour les arrondis
/// et la taille du texte.
pub fn theme_value_ok(var: &str, value: &str) -> bool {
    if var.starts_with("--color-") {
        let hex = value.strip_prefix('#').unwrap_or_default();
        return matches!(hex.len(), 3 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit());
    }
    let (number, unit) = match value.strip_suffix("px") {
        Some(n) => (n, "px"),
        None => match value.strip_suffix("rem") {
            Some(n) => (n, "rem"),
            None => return false,
        },
    };
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return false;
    }
    let Ok(n) = number.parse::<f64>() else {
        return false;
    };
    let px = if unit == "rem" { n * 16.0 } else { n };
    if var == "--font-size-base" {
        (12.0..=20.0).contains(&px)
    } else {
        (0.0..=24.0).contains(&px)
    }
}

impl Manifest {
    /// Règles du manifeste ; `has` dit si un fichier est dans l'archive.
    pub fn validate(&self, has: impl Fn(&str) -> bool) -> Result<(), &'static str> {
        if self.format != 1 {
            return Err("manifeste : « format » doit valoir 1");
        }
        let name = self.name.trim();
        if name.is_empty() || name != self.name || name.chars().count() > super::MAX_NAME {
            return Err("manifeste : « name » vide ou trop long (60 caractères)");
        }
        let version_ok = (1..=super::MAX_SOFTWARE_VERSION).contains(&self.version.len())
            && !self
                .version
                .chars()
                .any(|c| c.is_control() || c.is_whitespace());
        if !version_ok {
            return Err("manifeste : « version » invalide (ex. 1.0.0)");
        }
        if self.description.len() > super::MAX_DESCRIPTION {
            return Err("manifeste : « description » trop longue (500 octets)");
        }
        let page_ok = |p: &str| path_ok(p) && is_html(p) && has(p);
        if !page_ok(&self.entry) {
            return Err("manifeste : « entry » doit être une page .html de l'archive");
        }
        let mut perms = self.permissions.clone();
        perms.sort();
        perms.dedup();
        if perms.len() != self.permissions.len()
            || self
                .permissions
                .iter()
                .any(|p| !PERMISSIONS.contains(&p.as_str()))
        {
            return Err("manifeste : permission inconnue ou en double");
        }
        let asks = |p: &str| self.permissions.iter().any(|x| x == p);
        if self.menu.is_some() != asks("menu") {
            return Err("manifeste : « menu » et la permission « menu » vont ensemble");
        }
        if self.home.is_some() != asks("home") {
            return Err("manifeste : « home » et la permission « home » vont ensemble");
        }
        if !self.theme.is_empty() && !asks("theme") {
            return Err("manifeste : « theme » demande la permission « theme »");
        }
        if let Some(menu) = &self.menu {
            if !title_ok(&menu.title) || !SECTIONS.contains(&menu.section.as_str()) {
                return Err("manifeste : « menu » invalide (titre de 30 caractères, rubrique discover, files ou community)");
            }
            if menu.page.as_deref().is_some_and(|p| !page_ok(p)) {
                return Err("manifeste : « menu.page » doit être une page .html de l'archive");
            }
        }
        if let Some(home) = &self.home {
            let size_ok = (200..=1200).contains(&home.width) && (120..=900).contains(&home.height);
            if !title_ok(&home.title) || !size_ok {
                return Err("manifeste : « home » invalide (titre de 30 caractères, largeur 200 à 1200, hauteur 120 à 900)");
            }
            if home.page.as_deref().is_some_and(|p| !page_ok(p)) {
                return Err("manifeste : « home.page » doit être une page .html de l'archive");
            }
        }
        if self.theme.len() > THEME_VARS.len()
            || self
                .theme
                .iter()
                .any(|(k, v)| !THEME_VARS.contains(&k.as_str()) || !theme_value_ok(k, v))
        {
            return Err("manifeste : « theme » contient une variable ou une valeur refusée");
        }
        Ok(())
    }
}

/// Lit et vérifie l'archive d'un plugin ; renvoie son manifeste.
pub fn read_manifest(bytes: &[u8]) -> Result<Manifest, &'static str> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_PLUGIN {
        return Err("archive vide ou trop lourde (8 Mo au plus)");
    }
    let archive = Archive::parse(bytes)?;
    if archive.entries.keys().any(|p| file_type(p).is_none()) {
        return Err("type de fichier refusé dans l'archive (voir la liste du guide)");
    }
    let entry = archive
        .entries
        .get(MANIFEST)
        .ok_or("manifest.json absent de la racine de l'archive")?;
    if entry.size > MAX_MANIFEST {
        return Err("manifest.json trop lourd (16 Ko)");
    }
    let raw = archive.read(MANIFEST)?;
    let manifest: Manifest = serde_json::from_slice(&raw)
        .map_err(|_| "manifest.json illisible (JSON strict, champs connus seulement)")?;
    manifest.validate(|p| archive.entries.contains_key(p))?;
    Ok(manifest)
}

/// Un fichier de l'archive d'un plugin, avec le type à servir.
pub fn read_file(bytes: &[u8], path: &str) -> Option<(&'static str, Vec<u8>)> {
    let mime = file_type(path)?;
    if !path_ok(path) {
        return None;
    }
    let data = Archive::parse(bytes).ok()?.read(path).ok()?;
    Some((mime, data))
}

#[cfg(test)]
#[path = "plugin_tests.rs"]
mod tests;

/// Un plugin qui peut à la fois lire des données de l'utilisateur
/// (catalogue, téléchargements, partages) et parler à internet pourrait
/// les envoyer ailleurs : ses mises à jour ne s'installent jamais sans accord.
pub fn can_leak<S: AsRef<str>>(permissions: &[S]) -> bool {
    let has = |p: &str| permissions.iter().any(|q| q.as_ref() == p);
    has("internet") && (has("catalogue") || has("downloads") || has("shares"))
}
