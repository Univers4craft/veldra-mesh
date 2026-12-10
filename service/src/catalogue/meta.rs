//! Listings to complete from the info sources other than TMDB (see
//! `crate::meta`): music, books and games, then movies and series that TMDB
//! did not find.

use rusqlite::params;
use veldra_core::listing::Listing;

use super::Catalogue;

/// Prefix of the attempts of these sources in `enrich_tried` (TMDB keeps the
/// source key alone).
pub const TRIED_PREFIX: &str = "meta:";

impl Catalogue {
    /// Listings of `category` published by `publisher`, not yet sorted.
    pub fn unsorted(
        &self,
        category: &str,
        publisher: &str,
        prefix: &str,
        version: u32,
        limit: u32,
    ) -> rusqlite::Result<Vec<(Listing, String)>> {
        self.init_enrich()?;
        let mut stmt = self.db.prepare(
            "SELECT json, origin FROM fiches
             WHERE category = ?5 AND demo = 0 AND publisher = ?1 AND source IS NOT NULL
               AND ?2 || source NOT IN (SELECT source FROM enrich_tried WHERE version >= ?3)
             LIMIT ?4",
        )?;
        let rows = stmt.query_map(params![publisher, prefix, version, limit, category], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(json, origin)| Some((serde_json::from_str(&json).ok()?, origin)))
            .collect())
    }

    /// Listings of this PC (imports, folders, shares) without a poster or
    /// summary, not yet searched by this version, or before
    /// `retry_before`. Movies and series only after a TMDB attempt;
    /// games only if `with_games` (IGDB keys present). Listings from a full
    /// rescan come after the new ones.
    pub fn missing_meta(
        &self,
        limit: u32,
        version: u32,
        games_version: u32,
        retry_before: u64,
        with_games: bool,
    ) -> rusqlite::Result<Vec<(Listing, String)>> {
        self.init_enrich()?;
        let mut stmt = self.db.prepare(
            "SELECT json, origin FROM fiches
             WHERE demo = 0 AND origin != 'pair' AND source IS NOT NULL
               AND (has_image = 0 OR NOT EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc))
               AND (category IN ('musique', 'livre', 'logiciel', 'document') OR (?5 AND category = 'jeu')
                    OR (category IN ('film', 'serie')
                        AND source IN (SELECT source FROM enrich_tried)))
               AND ?4 || source NOT IN (SELECT source FROM enrich_tried
                                        WHERE at >= ?3 AND version >=
                                            CASE WHEN fiches.category = 'jeu' THEN ?6 ELSE ?2 END)
             ORDER BY EXISTS (SELECT 1 FROM rescan_items r WHERE r.src = fiches.source) ASC,
                      has_image + EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc) ASC,
                      published_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(
            params![
                limit,
                version,
                retry_before as i64,
                TRIED_PREFIX,
                with_games,
                games_version
            ],
            |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
        )?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(json, origin)| Some((serde_json::from_str(&json).ok()?, origin)))
            .collect())
    }

    /// Forgets the attempts made on the still incomplete listings of these
    /// categories, so that a rerun searches them again. `prefix` is
    /// `TRIED_PREFIX` for these sources, an empty string for TMDB.
    pub fn forget_tried(&self, categories: &[&str], prefix: &str) -> rusqlite::Result<usize> {
        self.init_enrich()?;
        let mut n = 0;
        for category in categories {
            n += self.db.execute(
                "DELETE FROM enrich_tried WHERE source IN (
                    SELECT ?2 || source FROM fiches
                    WHERE category = ?1 AND source IS NOT NULL
                      AND (has_image = 0 OR NOT EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc)))",
                params![category, prefix],
            )?;
        }
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::source_key;

    fn listing(id: &Identity, title: &str, category: Category) -> Listing {
        ListingBody {
            version: FORMAT_VERSION,
            category,
            title: title.into(),
            year: None,
            description: String::new(),
            tags: Vec::new(),
            details: BTreeMap::new(),
            external_ids: BTreeMap::from([("archive_org".into(), title.into())]),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: id.public_key_hex(),
            publisher_name: "x".into(),
            published_at: 1,
        }
        .sign(id)
        .unwrap()
    }

    #[test]
    fn listings_for_the_other_sources() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let album = listing(&id, "Polaris", Category::Music);
        let series = listing(&id, "Prison School", Category::Series);
        c.insert(&album, "src1").unwrap();
        c.insert(&series, "moi").unwrap();
        // Images have no info source.
        c.insert(&listing(&id, "Photo", Category::Image), "src1")
            .unwrap();
        c.insert(&listing(&id, "Pair", Category::Music), "pair")
            .unwrap();
        let titles = |c: &Catalogue| -> Vec<String> {
            c.missing_meta(10, 1, 1, 100, true)
                .unwrap()
                .into_iter()
                .map(|(f, _)| f.body.title)
                .collect()
        };
        // The series waits for TMDB first.
        assert_eq!(titles(&c), ["Polaris"]);
        c.mark_tried(&source_key(&series).unwrap(), 150, 4).unwrap();
        assert_eq!(titles(&c).len(), 2);
        let key = format!("{TRIED_PREFIX}{}", source_key(&album).unwrap());
        c.mark_tried(&key, 150, 1).unwrap();
        assert_eq!(titles(&c), ["Prison School"]);
    }

    #[test]
    fn games_without_igdb_then_rerun() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let game = listing(&id, "Celeste", Category::Game);
        c.insert(&game, "src1").unwrap();
        // Without IGDB keys, the game is not offered (hence not marked as tried).
        assert!(c.missing_meta(10, 1, 1, 100, false).unwrap().is_empty());
        assert_eq!(c.missing_meta(10, 1, 1, 100, true).unwrap().len(), 1);
        // Tried without success, then rerun: it comes back.
        let key = format!("{TRIED_PREFIX}{}", source_key(&game).unwrap());
        c.mark_tried(&key, 150, 1).unwrap();
        assert!(c.missing_meta(10, 1, 1, 100, true).unwrap().is_empty());
        // New search of the games: retried, without touching the others.
        assert_eq!(c.missing_meta(10, 1, 2, 100, true).unwrap().len(), 1);
        assert_eq!(c.forget_tried(&["jeu"], TRIED_PREFIX).unwrap(), 1);
        assert_eq!(c.missing_meta(10, 1, 1, 100, true).unwrap().len(), 1);
    }
}
