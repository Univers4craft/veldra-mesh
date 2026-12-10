//! TMDB complements of listings from other publishers (see
//! `veldra_core::complement`): stored separately, passed on to peers like
//! listings, and merged at display time when the signed listing lacks the info.

use rusqlite::{params, OptionalExtension};
use veldra_core::complement::Complement;

use super::Catalogue;

/// At most a few different publishers per listing: a peer cannot
/// fill the catalogue with competing complements.
const MAX_PER_LISTING: i64 = 3;
/// Clock advance tolerated on the date of a complement.
const MAX_CLOCK_SKEW: u64 = 24 * 3600;

impl Catalogue {
    pub(super) fn init_complements(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS complements (
                 fiche_id TEXT NOT NULL,
                 publisher TEXT NOT NULL,
                 published_at INTEGER NOT NULL,
                 json TEXT NOT NULL,
                 PRIMARY KEY (fiche_id, publisher)
             );",
        )
    }

    /// Stores a verified complement, if it targets a listing received from a peer (the
    /// listings of this PC have their own info). An older complement
    /// from the same publisher is replaced; a more recent one is kept.
    pub fn insert_complement(&self, c: &Complement) -> Result<bool, String> {
        c.verify().map_err(|e| e.to_string())?;
        let b = &c.body;
        let db = &self.db;
        // Lowercase key only (see `insert`), and not from a hidden
        // sharer.
        if !super::masked::is_key(&b.publisher) || self.is_masked(&b.publisher).unwrap_or(false) {
            return Ok(false);
        }
        // Date in the future: refused, so that no publisher gets ahead of
        // the others by cheating on the time.
        if b.published_at > crate::import::text::now() + MAX_CLOCK_SKEW {
            return Ok(false);
        }
        let known: bool = db
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM fiches WHERE id = ?1 AND origin = 'pair')",
                [&b.listing],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        if !known {
            return Ok(false);
        }
        let existing: Option<i64> = db
            .query_row(
                "SELECT published_at FROM complements WHERE fiche_id = ?1 AND publisher = ?2",
                params![b.listing, b.publisher],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        match existing {
            Some(at) if at >= b.published_at as i64 => return Ok(false),
            None => {
                let others: i64 = db
                    .query_row(
                        "SELECT COUNT(*) FROM complements WHERE fiche_id = ?1",
                        [&b.listing],
                        |r| r.get(0),
                    )
                    .map_err(|e| e.to_string())?;
                if others >= MAX_PER_LISTING {
                    return Ok(false);
                }
            }
            Some(_) => {}
        }
        let json = serde_json::to_string(c).map_err(|e| e.to_string())?;
        // REPLACE gives a new row: the peers' cursor sees it again.
        db.execute(
            "INSERT OR REPLACE INTO complements (fiche_id, publisher, published_at, json)
             VALUES (?1, ?2, ?3, ?4)",
            params![b.listing, b.publisher, b.published_at as i64, json],
        )
        .map_err(|e| e.to_string())?;
        let work = format!("{}:{}", b.kind, b.tmdb);
        if super::works::is_valid(&work) {
            super::works::set(db, &b.listing, Some(&work)).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    /// Most recent complement of a listing.
    pub fn complement_for(&self, listing_id: &str) -> rusqlite::Result<Option<Complement>> {
        let json: Option<String> = self
            .db
            .query_row(
                "SELECT json FROM complements WHERE fiche_id = ?1
                 ORDER BY published_at DESC LIMIT 1",
                [listing_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(json.and_then(|j| serde_json::from_str(&j).ok()))
    }

    /// Transmissible complements after the cursor `after` (row number).
    pub fn complements_since(
        &self,
        after: i64,
        limit: u32,
    ) -> rusqlite::Result<Vec<(i64, Complement)>> {
        let mut stmt = self.db.prepare(
            "SELECT rowid, json FROM complements WHERE rowid > ?1 ORDER BY rowid ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after, limit], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(row, json)| Some((row, serde_json::from_str(&json).ok()?)))
            .collect())
    }

    /// Removes the complements whose listing has disappeared.
    pub(super) fn drop_orphan_complements(&self) -> rusqlite::Result<usize> {
        self.db.execute(
            "DELETE FROM complements WHERE fiche_id NOT IN (SELECT id FROM fiches)",
            [],
        )
    }
}

#[cfg(test)]
mod tests {
    use veldra_core::complement::{ComplementBody, COMPLEMENT_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::testdata;

    fn complement(listing: &str, key: &Identity, at: u64) -> Complement {
        ComplementBody {
            version: COMPLEMENT_VERSION,
            listing: listing.into(),
            tmdb: 603,
            kind: "movie".into(),
            original_title: "The Matrix".into(),
            original_language: "en".into(),
            year: Some(1999),
            genres: vec!["Action".into()],
            runtime: Some(136),
            overview: "Résumé.".into(),
            image_hex: Some("ffd8ff".into()),
            publisher: key.public_key_hex(),
            published_at: at,
        }
        .sign(key)
        .unwrap()
    }

    #[test]
    fn supplements_sorted_and_bounded() {
        let c = Catalogue::in_memory().unwrap();
        testdata::seed(&c).unwrap();
        let id: String =
            c.db.query_row("SELECT id FROM fiches LIMIT 1", [], |r| r.get(0))
                .unwrap();
        let key = Identity::generate();
        // Listing from this PC: no complement coming from elsewhere.
        assert_eq!(c.insert_complement(&complement(&id, &key, 1)), Ok(false));
        c.db.execute_batch("UPDATE fiches SET origin = 'pair'")
            .unwrap();
        // Date in the future: refused.
        let future = crate::import::text::now() + 10 * 24 * 3600;
        assert_eq!(
            c.insert_complement(&complement(&id, &key, future)),
            Ok(false)
        );
        // Unknown listing: ignored.
        let unknown = complement(&"0".repeat(32), &key, 1);
        assert_eq!(c.insert_complement(&unknown), Ok(false));
        // Known listing: stored, then replaced by a more recent one only.
        assert_eq!(c.insert_complement(&complement(&id, &key, 2)), Ok(true));
        assert_eq!(c.insert_complement(&complement(&id, &key, 1)), Ok(false));
        assert_eq!(c.insert_complement(&complement(&id, &key, 3)), Ok(true));
        assert_eq!(c.complement_for(&id).unwrap().unwrap().body.published_at, 3);
        // Forged: refused.
        let mut bad = complement(&id, &key, 9);
        bad.body.overview = "Autre".into();
        assert!(c.insert_complement(&bad).is_err());
        // No more than three publishers per listing.
        for _ in 0..5 {
            let _ = c.insert_complement(&complement(&id, &Identity::generate(), 4));
        }
        let n: i64 =
            c.db.query_row("SELECT COUNT(*) FROM complements", [], |r| r.get(0))
                .unwrap();
        assert_eq!(n, MAX_PER_LISTING);
        assert_eq!(c.complements_since(0, 10).unwrap().len(), 3);
        // The listing disappears: its complements too.
        c.remove_id(&id).unwrap();
        assert!(c.complement_for(&id).unwrap().is_none());
    }
}
