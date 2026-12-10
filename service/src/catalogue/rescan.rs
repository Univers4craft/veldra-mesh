//! Full rescan of the database (Settings › Catalogue sources): all
//! incomplete listings are searched again by TMDB and the other info
//! sources, and the "Other" listings of this PC sorted again, without
//! waiting for the 30-day delay.
//!
//! The rescan does no search itself: it clears the attempts already
//! recorded (`enrich_tried`) for the targeted listings, after keeping a copy of them,
//! and the usual passes pick them up in the background, after the
//! new listings. The list of targeted listings is used to track progress;
//! cancelling puts back the copied attempts of the listings not yet reprocessed.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::meta::TRIED_PREFIX as META_PREFIX;
use super::Catalogue;
use crate::meta::CLASS_TRIED_PREFIX;

/// Progress read by the interface.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Progress {
    pub started_at: u64,
    pub total: u64,
    pub done: u64,
    pub finished_at: Option<u64>,
    pub cancelled: bool,
}

impl Progress {
    pub fn active(&self) -> bool {
        self.finished_at.is_none()
    }
}

/// Listing without poster or without summary.
const INCOMPLETE: &str = "(f.has_image = 0
     OR NOT EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = f.id AND s.has_desc))";

impl Catalogue {
    pub(super) fn init_rescan(&self) -> rusqlite::Result<()> {
        self.init_enrich()?;
        self.init_complements()?;
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS rescan_state (
                 id INTEGER PRIMARY KEY CHECK (id = 1),
                 started_at INTEGER NOT NULL,
                 total INTEGER NOT NULL,
                 done INTEGER NOT NULL DEFAULT 0,
                 finished_at INTEGER,
                 cancelled INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS rescan_items (
                 src TEXT PRIMARY KEY,
                 tmdb INTEGER NOT NULL,
                 meta INTEGER NOT NULL,
                 classe INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS rescan_backup (
                 source TEXT PRIMARY KEY,
                 at INTEGER NOT NULL,
                 version INTEGER NOT NULL
             ) WITHOUT ROWID;",
        )
    }

    /// Starts a rescan: records the targeted listings and clears their attempts.
    /// `mine`: key of this PC (sorting of "Other" listings); `with_tmdb`: TMDB
    /// key present (otherwise movies and series stay at their last TMDB
    /// attempt, which the other sources wait for). Returns the number of listings.
    pub fn rescan_begin(&self, mine: &str, with_tmdb: bool, now: u64) -> rusqlite::Result<u64> {
        self.init_rescan()?;
        let tx = self.db.unchecked_transaction()?;
        tx.execute_batch("DELETE FROM rescan_items; DELETE FROM rescan_backup;")?;
        let sql = format!(
            "INSERT INTO rescan_items (src, tmdb, meta, classe)
             SELECT src, tmdb, meta, classe FROM (
                 SELECT f.source AS src,
                        (?2 AND f.category IN ('film', 'serie') AND {INCOMPLETE}
                         AND (f.origin != 'pair'
                              OR NOT EXISTS (SELECT 1 FROM complements c WHERE c.fiche_id = f.id))) AS tmdb,
                        (f.origin != 'pair' AND {INCOMPLETE}
                         AND (f.category IN ('musique', 'livre', 'logiciel', 'document', 'jeu')
                              OR (f.category IN ('film', 'serie')
                                  AND (?2 OR f.source IN (SELECT source FROM enrich_tried))))) AS meta,
                        (f.category = 'autre' AND f.publisher = ?1) AS classe
                 FROM fiches f
                 WHERE f.demo = 0 AND f.source IS NOT NULL)
             WHERE tmdb OR meta OR classe"
        );
        let total = tx.execute(&sql, params![mine, with_tmdb])? as u64;
        // Copy of the cleared attempts, put back if the rescan is cancelled.
        tx.execute_batch(&format!(
            "INSERT OR IGNORE INTO rescan_backup (source, at, version)
                 SELECT t.source, t.at, t.version FROM rescan_items r
                 JOIN enrich_tried t ON t.source = r.src WHERE r.tmdb
             UNION ALL
                 SELECT t.source, t.at, t.version FROM rescan_items r
                 JOIN enrich_tried t ON t.source = '{META_PREFIX}' || r.src WHERE r.meta
             UNION ALL
                 SELECT t.source, t.at, t.version FROM rescan_items r
                 JOIN enrich_tried t ON t.source = '{CLASS_TRIED_PREFIX}' || r.src WHERE r.classe;
             DELETE FROM enrich_tried WHERE source IN (SELECT source FROM rescan_backup);"
        ))?;
        tx.execute(
            "INSERT OR REPLACE INTO rescan_state (id, started_at, total, done, finished_at, cancelled)
             VALUES (1, ?1, ?2, 0, NULL, 0)",
            params![now as i64, total as i64],
        )?;
        tx.commit()?;
        Ok(total)
    }

    /// Progress of the last rescan (`None`: never started). Readable from
    /// a read connection.
    pub fn rescan_progress(&self) -> rusqlite::Result<Option<Progress>> {
        let state = self
            .db
            .query_row(
                "SELECT started_at, total, done, finished_at, cancelled FROM rescan_state WHERE id = 1",
                [],
                |r| {
                    Ok(Progress {
                        started_at: r.get::<_, i64>(0)? as u64,
                        total: r.get::<_, i64>(1)? as u64,
                        done: r.get::<_, i64>(2)? as u64,
                        finished_at: r.get::<_, Option<i64>>(3)?.map(|v| v as u64),
                        cancelled: r.get(4)?,
                    })
                },
            )
            .optional();
        // Tables not yet created (read connection opened before): nothing.
        let mut state = match state {
            Ok(state) => state,
            Err(rusqlite::Error::SqliteFailure(_, Some(m))) if m.contains("no such table") => None,
            Err(e) => return Err(e),
        };
        if let Some(p) = state.as_mut().filter(|p| p.active()) {
            p.done = self.rescan_done(p.started_at)?.min(p.total);
        }
        Ok(state)
    }

    /// Targeted listings already reprocessed: each planned step has been redone
    /// since `started`, or no longer applies (listing completed, sorted,
    /// complement received, listing gone).
    fn rescan_done(&self, started: u64) -> rusqlite::Result<u64> {
        let tried = |prefix: &str| {
            format!(
                "EXISTS (SELECT 1 FROM enrich_tried t WHERE t.source = '{prefix}' || r.src AND t.at >= ?1)"
            )
        };
        let sql = format!(
            "SELECT COUNT(*) FROM rescan_items r LEFT JOIN fiches f ON f.source = r.src
             WHERE f.id IS NULL OR (
                 (r.tmdb = 0 OR {tmdb} OR NOT {INCOMPLETE} OR f.category NOT IN ('film', 'serie')
                  OR EXISTS (SELECT 1 FROM complements c WHERE c.fiche_id = f.id))
                 AND (r.meta = 0 OR {meta} OR NOT {INCOMPLETE})
                 AND (r.classe = 0 OR {class} OR f.category != 'autre'))",
            tmdb = tried(""),
            meta = tried(META_PREFIX),
            class = tried(CLASS_TRIED_PREFIX),
        );
        self.db
            .query_row(&sql, [started as i64], |r| r.get::<_, i64>(0))
            .map(|n| n as u64)
    }

    /// Closes the current rescan (all listings reprocessed, or passes
    /// finished): the final figure is kept, the list forgotten.
    pub fn rescan_finish(&self, now: u64) -> rusqlite::Result<()> {
        self.init_rescan()?;
        let Some(p) = self.rescan_progress()?.filter(Progress::active) else {
            return Ok(());
        };
        let tx = self.db.unchecked_transaction()?;
        tx.execute(
            "UPDATE rescan_state SET done = ?1, finished_at = ?2 WHERE id = 1",
            params![p.done as i64, now as i64],
        )?;
        tx.execute_batch("DELETE FROM rescan_items; DELETE FROM rescan_backup;")?;
        tx.commit()
    }

    /// Cancels the rescan: listings not yet reprocessed get their
    /// old attempts back, and will not be searched again before their usual date.
    pub fn rescan_cancel(&self, now: u64) -> rusqlite::Result<()> {
        self.init_rescan()?;
        let Some(p) = self.rescan_progress()?.filter(Progress::active) else {
            return Ok(());
        };
        let tx = self.db.unchecked_transaction()?;
        // An attempt redone since the start of the rescan is kept (OR IGNORE).
        tx.execute_batch(
            "INSERT OR IGNORE INTO enrich_tried (source, at, version)
                 SELECT source, at, version FROM rescan_backup;
             DELETE FROM rescan_items; DELETE FROM rescan_backup;",
        )?;
        tx.execute(
            "UPDATE rescan_state SET done = ?1, finished_at = ?2, cancelled = 1 WHERE id = 1",
            params![p.done as i64, now as i64],
        )?;
        tx.commit()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::source_key;

    fn listing(
        key: &Identity,
        category: Category,
        title: &str,
        image: bool,
    ) -> veldra_core::listing::Listing {
        ListingBody {
            version: FORMAT_VERSION,
            category,
            title: title.into(),
            year: None,
            description: if image {
                "Résumé".into()
            } else {
                String::new()
            },
            tags: Vec::new(),
            details: BTreeMap::new(),
            external_ids: [("archive".to_owned(), title.to_owned())].into(),
            size_bytes: 1,
            magnet: None,
            image_hex: image.then(|| "ffd8ff".into()),
            licence: String::new(),
            publisher: key.public_key_hex(),
            publisher_name: "moi".into(),
            published_at: 100,
        }
        .sign(key)
        .unwrap()
    }

    #[test]
    fn rescan_tracked_then_cancelled() {
        let c = Catalogue::in_memory().unwrap();
        let key = Identity::generate();
        let mine = key.public_key_hex();
        let film = listing(&key, Category::Film, "film", false);
        let book = listing(&key, Category::Book, "livre", false);
        let complete = listing(&key, Category::Music, "complet", true);
        let other = listing(&key, Category::Other, "autre", false);
        for f in [&film, &book, &complete, &other] {
            c.insert(f, "archive").unwrap();
        }
        let (sf, sl, sa) = (
            source_key(&film).unwrap(),
            source_key(&book).unwrap(),
            source_key(&other).unwrap(),
        );
        c.mark_tried(&sf, 50, 5).unwrap();
        c.mark_tried(&format!("{META_PREFIX}{sl}"), 50, 3).unwrap();
        assert!(c.rescan_progress().unwrap().is_none());

        // Movie (TMDB + other sources), book, "Other"; not the complete listing.
        assert_eq!(c.rescan_begin(&mine, true, 100).unwrap(), 3);
        let p = c.rescan_progress().unwrap().unwrap();
        assert_eq!((p.total, p.done, p.active()), (3, 0, true));
        // The attempts were cleared: the passes pick these listings up again.
        assert!(!c
            .missing_info(crate::catalogue::Todo::Imports, 10, 5, 0)
            .unwrap()
            .is_empty());

        // The book is picked up, the "Other" listing is sorted into software.
        c.mark_tried(&format!("{META_PREFIX}{sl}"), 120, 3).unwrap();
        c.mark_tried(&format!("{CLASS_TRIED_PREFIX}{sa}"), 120, 2)
            .unwrap();
        assert_eq!(c.rescan_progress().unwrap().unwrap().done, 2);
        // The movie is only picked up by TMDB: the other sources are missing.
        c.mark_tried(&sf, 130, 5).unwrap();
        assert_eq!(c.rescan_progress().unwrap().unwrap().done, 2);

        // Cancelled: the TMDB attempt redone during the rescan is kept, not
        // the old one.
        c.rescan_cancel(140).unwrap();
        let p = c.rescan_progress().unwrap().unwrap();
        assert!(p.cancelled && !p.active());
        assert_eq!(p.done, 2);
        let at: i64 =
            c.db.query_row(
                "SELECT at FROM enrich_tried WHERE source = ?1",
                [&sf],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(at, 130);
    }

    #[test]
    fn cancel_restores_the_old_attempts() {
        let c = Catalogue::in_memory().unwrap();
        let key = Identity::generate();
        let book = listing(&key, Category::Book, "livre", false);
        c.insert(&book, "archive").unwrap();
        let tried = format!("{META_PREFIX}{}", source_key(&book).unwrap());
        c.mark_tried(&tried, 50, 3).unwrap();
        assert_eq!(
            c.rescan_begin(&key.public_key_hex(), false, 100).unwrap(),
            1
        );
        assert!(c.missing_meta(10, 3, 4, 60, true).unwrap().len() == 1);
        c.rescan_cancel(110).unwrap();
        // Old attempt put back: the listing waits for its usual date again.
        assert!(c.missing_meta(10, 3, 4, 40, true).unwrap().is_empty());
    }

    #[test]
    fn end_keeps_the_figure() {
        let c = Catalogue::in_memory().unwrap();
        let key = Identity::generate();
        let book = listing(&key, Category::Book, "livre", false);
        c.insert(&book, "archive").unwrap();
        c.rescan_begin(&key.public_key_hex(), false, 100).unwrap();
        c.mark_tried(
            &format!("{META_PREFIX}{}", source_key(&book).unwrap()),
            105,
            3,
        )
        .unwrap();
        c.rescan_finish(110).unwrap();
        let p = c.rescan_progress().unwrap().unwrap();
        assert_eq!(
            (p.done, p.total, p.finished_at, p.cancelled),
            (1, 1, Some(110), false)
        );
    }
}
