//! Settings › Updates: where new versions come from, and whether
//! they install on their own. Kept in `maj/source.json`.
//!
//! - GitHub (default): the repository Releases; if GitHub does not answer,
//!   the other Veldra instances serve as a fallback, with the same verified signature.
//! - Peer to peer: only the other Veldra instances.
//! - Disabled.
//!
//! By default, a new version is downloaded and verified, then
//! waits for the user to click "Install" (`auto` = false).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Github,
    #[serde(rename = "pair")]
    Peer,
    #[serde(rename = "aucune")]
    Off,
}

impl Source {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "pair" => Some(Self::Peer),
            "github" => Some(Self::Github),
            "aucune" => Some(Self::Off),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Peer => "pair",
            Self::Github => "github",
            Self::Off => "aucune",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub source: Source,
    /// Install without asking (false by default).
    #[serde(default)]
    pub auto: bool,
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("source.json")
}

/// Saved choice; GitHub and manual validation if there is none or if it
/// is unreadable.
pub fn load(file: &Path) -> Choice {
    std::fs::read(file)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Choice>(&raw).ok())
        .unwrap_or_default()
}

pub fn save(file: &Path, choice: Choice) -> std::io::Result<()> {
    let json = serde_json::to_vec(&choice).map_err(std::io::Error::other)?;
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, json)?;
    std::fs::rename(tmp, file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn github_and_manual_validation_by_default() {
        let dir = tempfile::tempdir().unwrap();
        let f = file(dir.path());
        assert_eq!(
            load(&f),
            Choice {
                source: Source::Github,
                auto: false
            }
        );
        save(
            &f,
            Choice {
                source: Source::Peer,
                auto: true,
            },
        )
        .unwrap();
        assert_eq!(
            load(&f),
            Choice {
                source: Source::Peer,
                auto: true
            }
        );
        // File from an earlier version: no `auto` field.
        std::fs::write(&f, "{\"source\":\"pair\"}").unwrap();
        assert_eq!(
            load(&f),
            Choice {
                source: Source::Peer,
                auto: false
            }
        );
        std::fs::write(&f, "{\"source\":\"autre\"}").unwrap();
        assert_eq!(load(&f).source, Source::Github);
        assert_eq!(Source::parse("aucune"), Some(Source::Off));
        assert_eq!(Source::parse("x"), None);
    }
}
