//! Identifiers that changed: a listing's identifier is the start of
//! its signature, so a listing of this PC that is redone (TMDB info, sorting,
//! folder re-read) gets a new one. The already displayed list, a notification or a
//! link keep the old one: it still leads to the listing, never to "Listing
//! not found".

use rusqlite::{params, Connection, OptionalExtension};

use super::Catalogue;

/// Lifetime of an old identifier (90 days).
const KEEP_SECS: i64 = 90 * 86_400;

impl Catalogue {
    pub(super) fn init_moves(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS fiche_moves (
                 old_id TEXT PRIMARY KEY,
                 new_id TEXT NOT NULL,
                 at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS fiche_moves_new ON fiche_moves(new_id);
             CREATE TRIGGER IF NOT EXISTS fiche_moves_delete AFTER DELETE ON fiches
             BEGIN DELETE FROM fiche_moves WHERE new_id = old.id; END;",
        )?;
        self.db.execute(
            "DELETE FROM fiche_moves WHERE at < unixepoch() - ?1",
            [KEEP_SECS],
        )?;
        Ok(())
    }

    /// Current identifier of listing `id`: itself if it exists (or if it
    /// never changed), otherwise that of its new version.
    pub fn current_id(&self, id: &str) -> rusqlite::Result<String> {
        let exists: bool = self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if exists {
            return Ok(id.to_owned());
        }
        // Database from before this table (reader opened before the update):
        // no known old identifier.
        let moved: Option<String> = self
            .db
            .query_row(
                "SELECT new_id FROM fiche_moves WHERE old_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()
            .unwrap_or(None);
        Ok(moved.unwrap_or_else(|| id.to_owned()))
    }
}

/// Before replacing the listing of `source` by `new_id`: its current
/// identifier, and those that already led to it, now lead to `new_id`.
pub(super) fn record(db: &Connection, source: Option<&str>, new_id: &str) -> rusqlite::Result<()> {
    let Some(source) = source else {
        return Ok(());
    };
    db.execute(
        "UPDATE fiche_moves SET new_id = ?2
         WHERE new_id IN (SELECT id FROM fiches WHERE source = ?1 AND id != ?2)",
        params![source, new_id],
    )?;
    db.execute(
        "INSERT OR REPLACE INTO fiche_moves (old_id, new_id, at)
         SELECT id, ?2, unixepoch() FROM fiches WHERE source = ?1 AND id != ?2",
        params![source, new_id],
    )?;
    db.execute("DELETE FROM fiche_moves WHERE old_id = ?1", [new_id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::Catalogue;

    fn body(key: &Identity, category: Category) -> ListingBody {
        ListingBody {
            version: FORMAT_VERSION,
            category,
            title: "Super Cube".into(),
            year: Some(2025),
            description: String::new(),
            tags: vec!["dossier".into()],
            details: BTreeMap::new(),
            external_ids: BTreeMap::from([("dossier".to_owned(), "5e5b".to_owned())]),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: key.public_key_hex(),
            publisher_name: "Test".into(),
            published_at: 1,
        }
    }

    #[test]
    fn remade_listing_stays_findable_by_old_identifiers() {
        let key = Identity::generate();
        let c = Catalogue::in_memory().unwrap();
        let first = body(&key, Category::Other).sign(&key).unwrap();
        c.insert(&first, "moi").unwrap();
        // Sorted into series, then completed by TMDB: two new signatures.
        let second = body(&key, Category::Series).sign(&key).unwrap();
        c.insert(&second, "moi").unwrap();
        let mut third = body(&key, Category::Series);
        third.description = "Lors d'un accident…".into();
        let third = third.sign(&key).unwrap();
        c.insert(&third, "moi").unwrap();

        assert!(c.get(&first.id()).unwrap().is_none());
        for old in [first.id(), second.id(), third.id()] {
            let id = c.current_id(&old).unwrap();
            assert_eq!(id, third.id());
            assert_eq!(c.get(&id).unwrap().unwrap().id, third.id());
        }
        // Listing removed: its old identifiers no longer lead anywhere.
        c.remove_id(&third.id()).unwrap();
        assert_eq!(c.current_id(&first.id()).unwrap(), first.id());
        assert_eq!(c.current_id("inconnu").unwrap(), "inconnu");
    }
}
