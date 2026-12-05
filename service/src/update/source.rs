//! Réglages › Mises à jour : d'où viennent les nouvelles versions, et si
//! elles s'installent seules. Gardé dans `maj/source.json`.
//!
//! - GitHub (par défaut) : les Releases du dépôt ; si GitHub ne répond pas,
//!   les autres Veldra servent de secours, avec la même signature vérifiée.
//! - Pair à pair : seulement les autres Veldra.
//! - Désactivées.
//!
//! Par défaut, une nouvelle version est téléchargée et vérifiée, puis
//! attend que l'utilisateur clique sur « Installer » (`auto` = faux).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    #[default]
    Github,
    Pair,
    Aucune,
}

impl Source {
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "pair" => Some(Self::Pair),
            "github" => Some(Self::Github),
            "aucune" => Some(Self::Aucune),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pair => "pair",
            Self::Github => "github",
            Self::Aucune => "aucune",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub source: Source,
    /// Installer sans demander (faux par défaut).
    #[serde(default)]
    pub auto: bool,
}

pub fn file(dir: &Path) -> PathBuf {
    dir.join("source.json")
}

/// Choix gardé ; GitHub et validation manuelle s'il n'y en a pas ou s'il
/// est illisible.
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
    fn github_et_validation_manuelle_par_defaut() {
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
                source: Source::Pair,
                auto: true,
            },
        )
        .unwrap();
        assert_eq!(
            load(&f),
            Choice {
                source: Source::Pair,
                auto: true
            }
        );
        // Fichier d'une version d'avant : pas de champ `auto`.
        std::fs::write(&f, "{\"source\":\"pair\"}").unwrap();
        assert_eq!(
            load(&f),
            Choice {
                source: Source::Pair,
                auto: false
            }
        );
        std::fs::write(&f, "{\"source\":\"autre\"}").unwrap();
        assert_eq!(load(&f).source, Source::Github);
        assert_eq!(Source::parse("aucune"), Some(Source::Aucune));
        assert_eq!(Source::parse("x"), None);
    }
}
