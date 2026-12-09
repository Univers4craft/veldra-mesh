//! Saisons à compléter (appli de l'accueil) : pour chaque série suivie, les
//! épisodes que l'utilisateur a (téléchargements et partages), ceux qu'on
//! trouve au catalogue, et ceux qui manquent encore partout.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use super::episodes;
use super::follows::Follow;
use crate::catalogue::WorkListing;

#[derive(Debug, Serialize, PartialEq)]
pub struct Available {
    pub episode: u16,
    #[serde(rename = "fiche")]
    pub listing: String,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct Season {
    pub season: u16,
    /// Épisodes de la saison (TMDB, sinon le plus grand numéro vu).
    pub total: u16,
    pub have: Vec<u16>,
    /// À télécharger : la meilleure fiche de chaque épisode manquant.
    pub available: Vec<Available>,
    /// Saison entière au catalogue, si on n'a pas tout.
    pub pack: Option<String>,
    /// Introuvables pour l'instant.
    pub missing: Vec<u16>,
}

#[derive(Debug, Serialize)]
pub struct Series {
    pub work: String,
    pub title: String,
    pub cover: Option<String>,
    pub seasons: Vec<Season>,
    pub missing: u32,
    pub available: u32,
}

/// `have` : épisodes et saisons entières possédés (« S01E02 », « S02 »).
pub fn report(f: &Follow, listings: &[WorkListing], have: &BTreeSet<String>) -> Series {
    // Épisodes au catalogue, par saison : meilleure fiche de chaque.
    let mut offered: BTreeMap<u16, BTreeMap<u16, &WorkListing>> = BTreeMap::new();
    let mut packs: BTreeMap<u16, &WorkListing> = BTreeMap::new();
    for listing in listings {
        let Some((season, episode)) = episodes::parse(&listing.name) else {
            continue;
        };
        let good = episodes::matches_quality(&listing.name, &f.quality);
        match episode {
            Some(e) => {
                let slot = offered
                    .entry(season)
                    .or_default()
                    .entry(e)
                    .or_insert(listing);
                if good && !episodes::matches_quality(&slot.name, &f.quality) {
                    *slot = listing;
                }
            }
            None => {
                let slot = packs.entry(season).or_insert(listing);
                if good && !episodes::matches_quality(&slot.name, &f.quality) {
                    *slot = listing;
                }
            }
        }
    }
    let mut numbers: BTreeSet<u16> = f.seasons.keys().copied().filter(|s| *s > 0).collect();
    numbers.extend(offered.keys().copied().filter(|s| *s > 0));
    numbers.extend(packs.keys().copied().filter(|s| *s > 0));
    numbers.extend(
        have.iter()
            .filter_map(|k| episodes::parse(k))
            .map(|(s, _)| s),
    );
    let seasons: Vec<Season> = numbers
        .into_iter()
        .map(|season| {
            let seen_max = offered
                .get(&season)
                .and_then(|m| m.keys().max().copied())
                .unwrap_or(0)
                .max(
                    have.iter()
                        .filter_map(|k| episodes::parse(k))
                        .filter(|(s, _)| *s == season)
                        .filter_map(|(_, e)| e)
                        .max()
                        .unwrap_or(0),
                );
            let total = f
                .seasons
                .get(&season)
                .copied()
                .unwrap_or(seen_max)
                .max(seen_max);
            let mut s = Season {
                season,
                total,
                have: Vec::new(),
                available: Vec::new(),
                pack: None,
                missing: Vec::new(),
            };
            for e in 1..=total {
                if episodes::owned(have, season, e) {
                    s.have.push(e);
                } else if let Some(listing) = offered.get(&season).and_then(|m| m.get(&e)) {
                    s.available.push(Available {
                        episode: e,
                        listing: listing.id.clone(),
                    });
                } else {
                    s.missing.push(e);
                }
            }
            if s.have.len() < usize::from(total) {
                s.pack = packs.get(&season).map(|p| p.id.clone());
            }
            s
        })
        .collect();
    Series {
        work: f.work.clone(),
        title: f.title.clone(),
        cover: f.cover.clone(),
        missing: seasons.iter().map(|s| s.missing.len() as u32).sum(),
        available: seasons.iter().map(|s| s.available.len() as u32).sum(),
        seasons,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(id: &str, name: &str) -> WorkListing {
        WorkListing {
            id: id.into(),
            title: "Lupin".into(),
            name: name.into(),
            published_at: 0,
            size_bytes: 0,
            has_image: false,
        }
    }

    #[test]
    fn owned_episodes_findable_and_missing() {
        let f = Follow {
            work: "tv:1".into(),
            title: "Lupin".into(),
            quality: "1080p".into(),
            seasons: [(1, 5), (2, 3)].into_iter().collect(),
            ..Default::default()
        };
        let listings = [
            listing("a", "lupin.s01e03.720p"),
            listing("b", "lupin.s01e03.1080p"),
            listing("c", "lupin.s01e04.720p"),
            listing("p", "lupin.s02.1080p"),
        ];
        let have = ["S01E01".to_owned(), "S01E02".to_owned()]
            .into_iter()
            .collect();
        let r = report(&f, &listings, &have);
        let s1 = &r.seasons[0];
        assert_eq!(s1.have, [1, 2]);
        assert_eq!(
            s1.available[0],
            Available {
                episode: 3,
                listing: "b".into()
            }
        );
        assert_eq!(s1.available[1].listing, "c");
        assert_eq!(s1.missing, [5]);
        let s2 = &r.seasons[1];
        assert_eq!(s2.missing, [1, 2, 3]);
        assert_eq!(s2.pack.as_deref(), Some("p"));
        assert_eq!(r.missing, 4);
    }
}
