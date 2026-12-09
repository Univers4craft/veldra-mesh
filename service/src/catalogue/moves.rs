//! Identifiants qui ont changé : l'identifiant d'une fiche est le début de
//! sa signature, donc une fiche de ce PC refaite (infos TMDB, rangement,
//! dossier relu) en change. La liste déjà affichée, une notification ou un
//! lien gardent l'ancien : il mène encore à la fiche, jamais à « Fiche
//! introuvable ».

use rusqlite::{params, Connection, OptionalExtension};

use super::Catalogue;

/// Durée de vie d'un ancien identifiant (90 jours).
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

    /// Identifiant actuel de la fiche `id` : lui-même s'il existe (ou s'il
    /// n'a jamais changé), sinon celui de sa nouvelle version.
    pub fn current_id(&self, id: &str) -> rusqlite::Result<String> {
        let exists: bool = self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        if exists {
            return Ok(id.to_owned());
        }
        // Base d'avant cette table (lecteur ouvert avant la mise à jour) :
        // pas d'ancien identifiant connu.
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

/// Avant de remplacer la fiche de `source` par `new_id` : son identifiant
/// actuel, et ceux qui menaient déjà à lui, mènent désormais à `new_id`.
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
        // Rangée en série, puis complétée par TMDB : deux nouvelles signatures.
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
        // Fiche retirée : ses anciens identifiants ne mènent plus nulle part.
        c.remove_id(&third.id()).unwrap();
        assert_eq!(c.current_id(&first.id()).unwrap(), first.id());
        assert_eq!(c.current_id("inconnu").unwrap(), "inconnu");
    }
}
