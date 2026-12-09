//! Œuvre de chaque fiche (« tv:1403 », « movie:603 », d'après TMDB), pour
//! regrouper tous les torrents d'une même série ou d'un même film. Gardée
//! dans une petite table à part : la retrouver dans `fiches.json` obligerait
//! à relire toutes les fiches.

use rusqlite::{params, Connection, OptionalExtension};
use veldra_core::listing::{Category, ListingBody};

use super::Catalogue;

/// Œuvre d'une fiche signée (identifiant TMDB inscrit par son éditeur).
pub fn of_body(b: &ListingBody) -> Option<String> {
    let kind = match b.category {
        Category::Series => "tv",
        Category::Film => "movie",
        _ => return None,
    };
    let id: u64 = b.external_ids.get("tmdb")?.parse().ok()?;
    (id > 0).then(|| format!("{kind}:{id}"))
}

/// « tv:1403 » ou « movie:603 » ; rien d'autre n'est accepté en recherche.
pub fn is_valid(work: &str) -> bool {
    work.split_once(':').is_some_and(|(kind, id)| {
        matches!(kind, "tv" | "movie")
            && !id.is_empty()
            && id.len() <= 12
            && id.bytes().all(|b| b.is_ascii_digit())
    })
}

/// Range (ou retire) l'œuvre de la fiche `id`.
pub fn set(db: &Connection, id: &str, work: Option<&str>) -> rusqlite::Result<()> {
    match work {
        Some(work) => db.execute(
            "INSERT OR REPLACE INTO fiche_works (id, work) VALUES (?1, ?2)",
            params![id, work],
        )?,
        None => db.execute("DELETE FROM fiche_works WHERE id = ?1", [id])?,
    };
    Ok(())
}

impl Catalogue {
    pub(super) fn init_works(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS fiche_works (
                 id TEXT PRIMARY KEY,
                 work TEXT NOT NULL
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS fiche_works_work ON fiche_works(work);
             CREATE TRIGGER IF NOT EXISTS fiche_works_delete AFTER DELETE ON fiches
             BEGIN DELETE FROM fiche_works WHERE id = old.id; END;",
        )
    }

    /// Remplissage unique, à la mise à jour : fiches signées puis compléments
    /// reçus (qui l'emportent, comme à l'affichage).
    pub(super) fn index_all_works(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "INSERT OR REPLACE INTO fiche_works (id, work)
             SELECT id, CASE category WHEN 'serie' THEN 'tv:' ELSE 'movie:' END
                        || json_extract(json, '$.external_ids.tmdb')
             FROM fiches
             WHERE category IN ('serie', 'film')
               AND CAST(json_extract(json, '$.external_ids.tmdb') AS INTEGER) > 0;
             INSERT OR REPLACE INTO fiche_works (id, work)
             SELECT fiche_id, json_extract(json, '$.kind') || ':' || json_extract(json, '$.tmdb')
             FROM complements
             WHERE json_extract(json, '$.kind') IN ('tv', 'movie')
               AND json_extract(json, '$.tmdb') > 0
               AND fiche_id IN (SELECT id FROM fiches);",
        )
    }

    /// L'œuvre connue pour la fiche `id`.
    pub fn work_of(&self, id: &str) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row("SELECT work FROM fiche_works WHERE id = ?1", [id], |r| {
                r.get(0)
            })
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Listing, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::SearchQuery;

    fn series(id: &Identity, title: &str, tmdb: Option<&str>) -> Listing {
        let mut external_ids = BTreeMap::from([("archive_org".to_owned(), title.to_owned())]);
        if let Some(t) = tmdb {
            external_ids.insert("tmdb".into(), t.into());
        }
        ListingBody {
            version: FORMAT_VERSION,
            category: Category::Series,
            title: title.into(),
            year: Some(2018),
            description: String::new(),
            tags: Vec::new(),
            details: BTreeMap::new(),
            external_ids,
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
    fn all_torrents_of_a_series() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let a = series(&id, "FBI S01E01", Some("80748"));
        c.insert(&a, "src1").unwrap();
        c.insert(&series(&id, "FBI S02 1080p", Some("80748")), "src1")
            .unwrap();
        c.insert(&series(&id, "FBI Most Wanted S01", Some("90089")), "src1")
            .unwrap();
        c.insert(&series(&id, "FBI sans TMDB", None), "src1")
            .unwrap();
        assert_eq!(c.work_of(&a.id()).unwrap().as_deref(), Some("tv:80748"));
        let found = c
            .search(&SearchQuery {
                work: Some("tv:80748".into()),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.total, 2);
        assert!(!is_valid("tv:1 OR 1=1"));
        assert!(!is_valid("jeu:12"));
    }

    #[test]
    fn series_sorted_by_season_then_episode() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        for t in [
            "The Pit S02E12 1080p",
            "The Pit S01 COMPLETE",
            "The Pit S02E03 1080p",
            "The Pit S02 1080p",
            "The Pit S02E02 1080p",
        ] {
            c.insert(&series(&id, t, Some("250307")), "src1").unwrap();
        }
        let found = c
            .search(&SearchQuery {
                work: Some("tv:250307".into()),
                sort: "recent".into(),
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let titles: Vec<&str> = found.items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "The Pit S01 COMPLETE",
                "The Pit S02 1080p",
                "The Pit S02E02 1080p",
                "The Pit S02E03 1080p",
                "The Pit S02E12 1080p",
            ]
        );
    }
}
