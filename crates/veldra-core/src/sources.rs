//! Catalogue sources (Settings > Sources) and shared folders
//! (My shares). These lists live in `settings.json`; everything coming
//! from the file or the interface is checked here.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::listing::Category;

/// "Automatic" category of a .torrent folder.
pub const AUTO_CATEGORY: &str = "auto";

pub const MAX_CUSTOM_SOURCES: usize = 30;
pub const MAX_SHARES: usize = 50;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogueSources {
    /// Import of free works from Archive.org.
    pub archive_org: bool,
    /// Listings received from other Veldra Mesh users.
    pub peers: bool,
    pub custom: Vec<CustomSource>,
    /// Frequency of source re-reads: "jour", "semaine" or
    /// "mois". Listings stay between two re-reads, even after a
    /// restart.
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

/// Source added by the user: an Archive.org collection, or an
/// RSS feed of torrents (as in any torrent client).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomSource {
    /// Short identifier, assigned at creation ("src1", "src2"...).
    pub id: String,
    /// "archive" or "rss".
    pub kind: String,
    pub name: String,
    /// Archive.org collection identifier or feed address.
    pub value: String,
    pub category: String,
    pub enabled: bool,
    /// Proposed to other users (see `proposal`).
    #[serde(default)]
    pub shared: bool,
    /// Username displayed with the proposal.
    #[serde(default)]
    pub pseudo: String,
    /// Adult content source: its listings carry the "adulte" tag, and
    /// it is cut off (listings withdrawn) while adult content is hidden.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub adult: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SharedFolder {
    pub path: PathBuf,
    pub category: String,
    /// Title displayed in the listing; empty = folder name.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// Username displayed as the publisher of the listing.
    #[serde(default)]
    pub pseudo: String,
    /// Existing .torrent of this folder: we verify instead of recomputing everything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<PathBuf>,
    /// Library: each subfolder (or file) of the folder becomes its
    /// own torrent, with its own listing, instead of a single torrent for
    /// the whole folder.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub library: bool,
    /// TMDB work chosen by hand ("movie:603", "tv:1399"), for
    /// example when answering a request: the listing takes this work
    /// instead of searching for it from the title. Empty = usual search.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub tmdb: String,
    /// Library: the only elements chosen (name in the folder), with
    /// their type and their .torrent. Empty = all elements of the folder.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<PickedItem>,
}

/// An element chosen from a library.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PickedItem {
    /// Path of the subfolder or file in the library
    /// folder, with "/" ("Films/Dune").
    pub name: String,
    pub category: String,
    /// Existing .torrent of this element: we verify instead of recomputing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub torrent: Option<PathBuf>,
}

/// Reads a TMDB work "movie:603" / "tv:1399".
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
    /// Delay between two re-reads of the sources, in seconds.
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
            // "auto": category guessed torrent by torrent (folders).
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
            // An address that contains a personal key never leaves the PC.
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

/// Chosen elements of a library: a simple name (no path),
/// without duplicates, a known category, an absolute .torrent.
fn sanitize_picks(items: Vec<PickedItem>) -> Vec<PickedItem> {
    let mut out: Vec<PickedItem> = Vec::new();
    for mut item in items {
        // Path in the folder, with "/": never ".." nor an
        // absolute path.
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

/// Elements a library can choose (like `MAX_LIBRARY_ITEMS`).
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
        // A library has no title or .torrent of its own: each element
        // has its own.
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

/// Archive.org collection identifier: letters, digits, `_ - .`.
/// .torrent folder: absolute path on this PC (never transmitted).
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
    fn keeps_valid_sources() {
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

    /// Absolute path on each system (Windows requires a drive letter).
    const ABS_FILMS: &str = if cfg!(windows) {
        "C:/home/a/Films"
    } else {
        "/home/a/Films"
    };

    #[test]
    fn absolute_and_unique_shares() {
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
    fn library_has_no_title_nor_torrent() {
        let raw = serde_json::json!({
            "path": ABS_FILMS, "category": "film", "title": "Mes films",
            "torrent": "/home/a/Films.torrent", "library": true,
        });
        let out = sanitize_shares(vec![serde_json::from_value(raw).unwrap()]);
        assert!(out[0].library);
        assert!(out[0].title.is_empty());
        assert!(out[0].torrent.is_none());
        // Settings from before: a single torrent per folder.
        let old: SharedFolder =
            serde_json::from_value(serde_json::json!({ "path": "/a", "category": "film" }))
                .unwrap();
        assert!(!old.library);
    }

    #[test]
    fn tmdb_work_picked() {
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
