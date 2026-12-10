//! Duplicates (home app): what the user has several times,
//! between their downloads and their shares. Two items are the same
//! thing if they have the same TMDB work (and the same episode for a series),
//! or failing that the same title, the same year and the same episode.

use std::collections::BTreeMap;

use serde::Serialize;

use super::episodes;
use crate::release_name;

/// An item the user owns.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Owned {
    /// "telechargement" or "partage".
    pub kind: &'static str,
    /// Torrent fingerprint.
    pub id: String,
    pub name: String,
    pub size_bytes: u64,
    /// Folder where it is located.
    pub folder: String,
    /// TMDB work of its listing, if known.
    #[serde(skip)]
    pub work: Option<String>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Group {
    pub title: String,
    pub items: Vec<Owned>,
    /// Space gained by keeping only the largest.
    pub reclaimable_bytes: u64,
}

/// Matching key of an item (`None`: too vague to compare).
pub fn key(name: &str, work: Option<&str>) -> Option<String> {
    let episode = episodes::key_of(name).unwrap_or_default();
    if let Some(work) = work {
        return Some(format!("{work}|{episode}"));
    }
    let r = release_name::parse(name);
    let title: String = r
        .title
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    (title.chars().count() >= 3).then(|| {
        format!(
            "{title}|{}|{episode}",
            r.year.map(|y| y.to_string()).unwrap_or_default()
        )
    })
}

pub fn groups(items: Vec<Owned>) -> Vec<Group> {
    let mut by_key: BTreeMap<String, Vec<Owned>> = BTreeMap::new();
    for item in items {
        if let Some(k) = key(&item.name, item.work.as_deref()) {
            by_key.entry(k).or_default().push(item);
        }
    }
    let mut list: Vec<Group> = by_key
        .into_values()
        .filter(|g| g.len() > 1 && !all_same_torrent(g))
        .map(|mut items| {
            items.sort_by_key(|i| std::cmp::Reverse(i.size_bytes));
            let reclaimable = items.iter().skip(1).map(|i| i.size_bytes).sum();
            let r = release_name::parse(&items[0].name);
            let mut title = if r.title.is_empty() {
                items[0].name.clone()
            } else {
                r.title.clone()
            };
            if let Some(e) = episodes::key_of(&items[0].name) {
                title = format!("{title} {e}");
            }
            Group {
                title,
                items,
                reclaimable_bytes: reclaimable,
            }
        })
        .collect();
    list.sort_by_key(|g| std::cmp::Reverse(g.reclaimable_bytes));
    list
}

/// The same torrent cannot be twice in the engine: never a duplicate.
fn all_same_torrent(items: &[Owned]) -> bool {
    items.iter().all(|i| i.id == items[0].id)
}

/// What the user already has of a listing (before downloading it).
pub fn already(items: &[Owned], name: &str, work: Option<&str>) -> Vec<Owned> {
    let Some(k) = key(name, work) else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|i| key(&i.name, i.work.as_deref()).as_deref() == Some(k.as_str()))
        .cloned()
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(kind: &'static str, id: &str, name: &str, size: u64, work: Option<&str>) -> Owned {
        Owned {
            kind,
            id: id.into(),
            name: name.into(),
            size_bytes: size,
            folder: String::new(),
            work: work.map(str::to_owned),
        }
    }

    #[test]
    fn same_movie_in_two_versions() {
        let items = vec![
            own("telechargement", "a", "Matrix.1999.1080p.BluRay", 8, None),
            own("partage", "b", "Matrix 1999 720p", 4, None),
            own("telechargement", "c", "Matrix.Reloaded.2003.1080p", 9, None),
            own("telechargement", "d", "Lupin.S01E01.1080p", 2, Some("tv:1")),
            own("telechargement", "e", "Lupin.S01E01.720p", 1, Some("tv:1")),
            own("telechargement", "f", "Lupin.S01E02.720p", 1, Some("tv:1")),
        ];
        let g = groups(items.clone());
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].title, "Matrix");
        assert_eq!(g[0].reclaimable_bytes, 4);
        assert_eq!(g[1].title, "Lupin S01E01");
        let a = already(&items, "Matrix (1999) MULTi 2160p", None);
        assert_eq!(a.len(), 2);
        assert!(already(&items, "XY", None).is_empty());
    }
}
