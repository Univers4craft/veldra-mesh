//! Choices made at first launch: continent and interface language.
//!
//! The list of offered languages lives in the interface; here we only keep
//! the choice, and the rule that places each language in a chat room.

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
    /// Language tag, for example "fr-CA" or "en-GB".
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

    /// Discards any unknown value rather than propagating it.
    pub fn sanitized(self) -> Self {
        Self {
            continent: self.continent.filter(|c| CONTINENTS.contains(&c.as_str())),
            locale: self.locale.filter(|l| is_locale(l)),
        }
    }

    /// Chat room of the user, once the language is chosen.
    pub fn chat_room(&self) -> Option<String> {
        self.locale.as_deref().map(chat_room)
    }
}

/// Variants of the same language share a room: French from France,
/// Canada or Belgium together, British and American English
/// together, and so on.
pub fn chat_room(locale: &str) -> String {
    locale
        .split(['-', '_'])
        .next()
        .unwrap_or(locale)
        .to_ascii_lowercase()
}

/// "fr", "fr-CA", "zh-Hant", "es-419": language of 2 or 3 letters,
/// followed by at most two short subtags.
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
