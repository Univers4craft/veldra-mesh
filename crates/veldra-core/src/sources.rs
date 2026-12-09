//! Sources du catalogue (Réglages > Sources) et dossiers partagés
//! (Mes partages). Ces listes vivent dans `settings.json` ; tout ce qui vient
//! du fichier ou de l'interface est vérifié ici.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::fiche::Category;

/// Catégorie « Automatique » d'un dossier de .torrent.
pub const AUTO_CATEGORY: &str = "auto";

pub const MAX_CUSTOM_SOURCES: usize = 30;
pub const MAX_SHARES: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueSources {
    /// Import des œuvres libres d'Archive.org.
    pub archive_org: bool,
    /// Fiches reçues des autres utilisateurs de Veldra Mesh.
    pub peers: bool,
    pub custom: Vec<CustomSource>,
    /// Fréquence de relecture des sources : « jour », « semaine » ou
    /// « mois ». Les fiches restent entre deux relectures, même après un
    /// redémarrage.
    pub refresh: String,
}

impl Default for CatalogueSources {
    fn default() -> Self {
        Self {
            archive_org: true,
            peers: true,
            custom: Vec::new(),
            refresh: "semaine".into(),
        }
    }
}

/// Source ajoutée par l'utilisateur : une collection d'Archive.org, ou un
/// flux RSS de torrents (comme dans n'importe quel client torrent).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomSource {
    /// Identifiant court, attribué à la création (« src1 », « src2 »…).
    pub id: String,
    /// « archive » ou « rss ».
    pub kind: String,
    pub name: String,
    /// Identifiant de collection Archive.org ou adresse du flux.
    pub value: String,
    pub category: String,
    pub enabled: bool,
    /// Proposée aux autres utilisateurs (voir `proposal`).
    #[serde(default)]
    pub shared: bool,
    /// Pseudo affiché avec la proposition.
    #[serde(default)]
    pub pseudo: String,
    /// Source de contenu X : ses fiches portent l'étiquette « adulte », et
    /// elle est coupée (fiches retirées) tant que le contenu X est masqué.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedFolder {
    pub path: PathBuf,
    pub category: String,
    /// Titre affiché dans la fiche ; vide = nom du dossier.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Pseudo affiché comme publieur de la fiche.
    #[serde(default)]
    pub pseudo: String,
    /// .torrent existant de ce dossier : on vérifie au lieu de tout recalculer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<PathBuf>,
    /// Bibliothèque : chaque sous-dossier (ou fichier) du dossier devient son
    /// propre torrent, avec sa propre fiche, au lieu d'un seul torrent pour
    /// tout le dossier.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library: bool,
    /// Œuvre TMDB choisie à la main (« movie:603 », « tv:1399 »), par
    /// exemple en répondant à une demande : la fiche prend cette œuvre au
    /// lieu de la chercher d'après le titre. Vide = recherche habituelle.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tmdb: String,
    /// Bibliothèque : les seuls éléments choisis (nom dans le dossier), avec
    /// leur type et leur .torrent. Vide = tous les éléments du dossier.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PickedItem>,
}

/// Un élément choisi d'une bibliothèque.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickedItem {
    /// Chemin du sous-dossier ou du fichier dans le dossier de la
    /// bibliothèque, avec des « / » (« Films/Dune »).
    pub name: String,
    pub category: String,
    /// .torrent existant de cet élément : on vérifie au lieu de recalculer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<PathBuf>,
}

/// Lit une œuvre TMDB « movie:603 » / « tv:1399 ».
pub fn parse_tmdb_work(work: &str) -> Option<(&'static str, u64)> {
    let (kind, id) = work.split_once(':')?;
    let kind = match kind {
        "movie" => "movie",
        "tv" => "tv",
        _ => return None,
    };
    let id: u64 = id.parse().ok().filter(|n| *n > 0)?;
    Some((kind, id))
}

pub const REFRESH_CHOICES: [&str; 3] = ["jour", "semaine", "mois"];

impl CatalogueSources {
    /// Délai entre deux relectures des sources, en secondes.
    pub fn refresh_secs(&self) -> u64 {
        const DAY: u64 = 86_400;
        match self.refresh.as_str() {
            "jour" => DAY,
            "mois" => 30 * DAY,
            _ => 7 * DAY,
        }
    }

    pub fn sanitized(mut self) -> Self {
        if !REFRESH_CHOICES.contains(&self.refresh.as_str()) {
            self.refresh = "semaine".into();
        }
        let mut seen = std::collections::HashSet::new();
        self.custom.retain_mut(|s| {
            s.name = s.name.trim().chars().take(60).collect();
            s.value = s.value.trim().to_owned();
            // « auto » : catégorie devinée torrent par torrent (dossiers).
            let auto = s.kind == "dossier" && s.category == AUTO_CATEGORY;
            if !auto && Category::parse(&s.category).is_none() {
                s.category = "autre".into();
            }
            let valid_id = !s.id.is_empty()
                && s.id.len() <= 16
                && s.id.bytes().all(|b| b.is_ascii_alphanumeric())
                && seen.insert(s.id.clone());
            let valid_value = match s.kind.as_str() {
                "archive" => is_collection(&s.value),
                "rss" => is_feed_url(&s.value),
                "dossier" => is_local_folder(&s.value),
                _ => false,
            };
            // Une adresse qui contient une clé personnelle ne sort jamais du PC.
            if s.shared && crate::proposal::check_shareable(&s.kind, &s.value).is_err() {
                s.shared = false;
            }
            s.pseudo = s.pseudo.trim().chars().take(40).collect();
            valid_id && valid_value && !s.name.is_empty()
        });
        self.custom.truncate(MAX_CUSTOM_SOURCES);
        self
    }
}

/// Éléments choisis d'une bibliothèque : un nom simple (pas de chemin),
/// sans doublon, une catégorie connue, un .torrent absolu.
fn sanitize_picks(items: Vec<PickedItem>) -> Vec<PickedItem> {
    let mut out: Vec<PickedItem> = Vec::new();
    for mut item in items {
        // Chemin dans le dossier, avec des « / » : jamais de « .. » ni de
        // chemin absolu.
        let simple = !item.name.contains('\\')
            && item
                .name
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != ".." && !p.contains(':'));
        if !simple || out.iter().any(|o| o.name == item.name) {
            continue;
        }
        if Category::parse(&item.category).is_none() {
            item.category = "autre".into();
        }
        item.torrent = item.torrent.filter(|t| {
            t.is_absolute()
                && t.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
        });
        out.push(item);
    }
    out.truncate(MAX_PICKED_ITEMS);
    out
}

/// Éléments qu'une bibliothèque peut choisir (comme `MAX_LIBRARY_ITEMS`).
pub const MAX_PICKED_ITEMS: usize = 5_000;

pub fn sanitize_shares(shares: Vec<SharedFolder>) -> Vec<SharedFolder> {
    let mut out: Vec<SharedFolder> = Vec::new();
    for mut s in shares {
        if !s.path.is_absolute() || out.iter().any(|o| o.path == s.path) {
            continue;
        }
        if Category::parse(&s.category).is_none() {
            s.category = "autre".into();
        }
        s.title = s.title.trim().chars().take(200).collect();
        s.description = s.description.trim().chars().take(2_000).collect();
        s.pseudo = s.pseudo.trim().chars().take(40).collect();
        // Une bibliothèque n'a ni titre ni .torrent à elle : chaque élément
        // a le sien.
        if s.library {
            s.title.clear();
            s.torrent = None;
            s.tmdb.clear();
            s.items = sanitize_picks(std::mem::take(&mut s.items));
        } else {
            s.items.clear();
        }
        if parse_tmdb_work(&s.tmdb).is_none() {
            s.tmdb.clear();
        }
        s.torrent = s.torrent.filter(|t| {
            t.is_absolute()
                && t.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("torrent"))
        });
        out.push(s);
    }
    out.truncate(MAX_SHARES);
    out
}

/// Identifiant de collection Archive.org : lettres, chiffres, `_ - .`.
/// Dossier de .torrent : chemin absolu de ce PC (jamais transmis).
pub fn is_local_folder(value: &str) -> bool {
    value.len() <= 1024 && std::path::Path::new(value).is_absolute()
}

pub fn is_collection(value: &str) -> bool {
    (2..=100).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
}

pub fn is_feed_url(value: &str) -> bool {
    (value.starts_with("https://") || value.starts_with("http://"))
        && value.len() <= 500
        && !value.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src(id: &str, kind: &str, value: &str) -> CustomSource {
        CustomSource {
            id: id.into(),
            kind: kind.into(),
            name: "Ma source".into(),
            value: value.into(),
            category: "film".into(),
            enabled: true,
            shared: false,
            pseudo: String::new(),
            adult: false,
        }
    }

    #[test]
    fn garde_les_sources_valables() {
        let s = CatalogueSources {
            custom: vec![
                src("src1", "archive", "silent_films"),
                src("src2", "rss", "https://exemple.org/flux.xml"),
                src("src3", "rss", "file:///etc/passwd"),
                src("src4", "archive", "../../x"),
                src("src1", "archive", "doublon"),
                src("src5", "ftp", "x"),
            ],
            ..Default::default()
        }
        .sanitized();
        let ids: Vec<_> = s.custom.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["src1", "src2"]);
    }

    /// Chemin absolu sur chaque système (Windows exige une lettre de lecteur).
    const ABS_FILMS: &str = if cfg!(windows) {
        "C:/home/a/Films"
    } else {
        "/home/a/Films"
    };

    #[test]
    fn partages_absolus_et_uniques() {
        let f = |p: &str| SharedFolder {
            path: p.into(),
            category: "inconnue".into(),
            title: String::new(),
            description: String::new(),
            pseudo: String::new(),
            torrent: None,
            library: false,
            tmdb: String::new(),
            items: Vec::new(),
        };
        let out = sanitize_shares(vec![f(ABS_FILMS), f("relatif"), f(ABS_FILMS)]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].category, "autre");
    }

    #[test]
    fn une_bibliotheque_n_a_ni_titre_ni_torrent() {
        let raw = serde_json::json!({
            "path": ABS_FILMS, "category": "film", "title": "Mes films",
            "torrent": "/home/a/Films.torrent", "library": true,
        });
        let out = sanitize_shares(vec![serde_json::from_value(raw).unwrap()]);
        assert!(out[0].library);
        assert!(out[0].title.is_empty());
        assert!(out[0].torrent.is_none());
        // Réglages d'avant : un seul torrent par dossier.
        let old: SharedFolder =
            serde_json::from_value(serde_json::json!({ "path": "/a", "category": "film" }))
                .unwrap();
        assert!(!old.library);
    }

    #[test]
    fn oeuvre_tmdb_choisie() {
        assert_eq!(parse_tmdb_work("movie:603"), Some(("movie", 603)));
        assert_eq!(parse_tmdb_work("tv:1399"), Some(("tv", 1399)));
        assert_eq!(parse_tmdb_work("tv:0"), None);
        assert_eq!(parse_tmdb_work("person:12"), None);
        assert_eq!(parse_tmdb_work(""), None);
        let share: SharedFolder = serde_json::from_value(serde_json::json!({
            "path": format!("{ABS_FILMS}/Matrix"), "category": "film", "tmdb": "film:603"
        }))
        .unwrap();
        assert!(sanitize_shares(vec![share])[0].tmdb.is_empty());
    }
}
