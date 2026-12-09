//! Choix faits au premier lancement : continent et langue de l'interface.
//!
//! La liste des langues proposées vit dans l'interface ; ici on ne garde que
//! le choix, et la règle qui range chaque langue dans un salon de discussion.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::fsutil;

pub const CONTINENTS: [&str; 6] = [
    "europe",
    "amerique_nord",
    "amerique_sud",
    "afrique",
    "asie",
    "oceanie",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InterfacePrefs {
    pub continent: Option<String>,
    /// Étiquette de langue, par exemple « fr-CA » ou « en-GB ».
    pub locale: Option<String>,
}

impl InterfacePrefs {
    pub fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|raw| serde_json::from_slice::<Self>(&raw).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        fsutil::write_private(path, &json)
    }

    /// Écarte toute valeur inconnue plutôt que de la propager.
    pub fn sanitized(self) -> Self {
        Self {
            continent: self.continent.filter(|c| CONTINENTS.contains(&c.as_str())),
            locale: self.locale.filter(|l| is_locale(l)),
        }
    }

    /// Salon de discussion de l'utilisateur, une fois la langue choisie.
    pub fn chat_room(&self) -> Option<String> {
        self.locale.as_deref().map(chat_room)
    }
}

/// Les variantes d'une même langue partagent un salon : français de France,
/// du Canada ou de Belgique ensemble, anglais britannique et américain
/// ensemble, et ainsi de suite.
pub fn chat_room(locale: &str) -> String {
    locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase()
}

/// « fr », « fr-CA », « zh-Hant », « es-419 » : langue de 2 ou 3 lettres,
/// suivie d'au plus deux sous-étiquettes courtes.
fn is_locale(value: &str) -> bool {
    let mut parts = value.split('-');
    let lang_ok = parts
        .next()
        .is_some_and(|l| (2..=3).contains(&l.len()) && l.bytes().all(|b| b.is_ascii_lowercase()));
    let rest: Vec<&str> = parts.collect();
    lang_ok
        && rest.len() <= 2
        && rest
            .iter()
            .all(|p| (2..=4).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_alphanumeric()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_share_a_room() {
        assert_eq!(chat_room("fr-FR"), "fr");
        assert_eq!(chat_room("fr-CA"), "fr");
        assert_eq!(chat_room("en-GB"), chat_room("en-US"));
        assert_ne!(chat_room("fr-CA"), chat_room("en-CA"));
    }

    #[test]
    fn refuses_unknown_values() {
        let prefs = InterfacePrefs {
            continent: Some("atlantide".into()),
            locale: Some("../../etc".into()),
        }
        .sanitized();
        assert_eq!(prefs, InterfacePrefs::default());
        let ok = InterfacePrefs {
            continent: Some("europe".into()),
            locale: Some("es-419".into()),
        }
        .sanitized();
        assert_eq!(ok.locale.as_deref(), Some("es-419"));
        assert_eq!(ok.chat_room().as_deref(), Some("es"));
    }
}
