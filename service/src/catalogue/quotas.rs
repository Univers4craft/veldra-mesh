//! Ce que le catalogue sait des clés de publication pour les quotas (voir
//! `crate::quotas`) : tampons de preuve de travail reçus ou calculés, et
//! nombre de fiches gardées par clé.

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension};

use super::Catalogue;

impl Catalogue {
    pub(super) fn init_quotas(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS key_work (
                 publisher TEXT PRIMARY KEY,
                 nonce INTEGER NOT NULL,
                 bits INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS fiches_publisher ON fiches(publisher);",
        )
    }

    /// Garde le tampon s'il est valide et meilleur que celui déjà connu.
    /// Renvoie le nombre de bits retenu pour la clé.
    pub fn record_key_work(&self, publisher: &str, nonce: u64) -> rusqlite::Result<u32> {
        let bits = veldra_core::key_work::bits(publisher, nonce);
        let known = self.key_work(publisher)?.map_or(0, |(_, b)| b);
        if bits > known {
            self.db.execute(
                "INSERT OR REPLACE INTO key_work (publisher, nonce, bits) VALUES (?1, ?2, ?3)",
                // SQLite n'a que des entiers signés : le nonce y est rangé tel quel.
                params![publisher, nonce as i64, bits],
            )?;
            return Ok(bits);
        }
        Ok(known)
    }

    /// Tampon connu pour cette clé : (nonce, bits).
    pub fn key_work(&self, publisher: &str) -> rusqlite::Result<Option<(u64, u32)>> {
        self.db
            .query_row(
                "SELECT nonce, bits FROM key_work WHERE publisher = ?1",
                [publisher],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get::<_, u32>(1)?)),
            )
            .optional()
    }

    /// Tampons à joindre à une page de fiches, pour leurs publieurs.
    pub fn key_works_for<'a>(
        &self,
        publishers: impl IntoIterator<Item = &'a str>,
    ) -> BTreeMap<String, u64> {
        publishers
            .into_iter()
            .filter_map(|p| {
                let (nonce, _) = self.key_work(p).ok().flatten()?;
                Some((p.to_owned(), nonce))
            })
            .collect()
    }

    /// Fiches gardées sur ce PC pour cette clé, toutes origines confondues.
    pub fn count_by_publisher(&self, publisher: &str) -> rusqlite::Result<u64> {
        self.db.query_row(
            "SELECT COUNT(*) FROM fiches WHERE publisher = ?1",
            [publisher],
            |r| r.get::<_, i64>(0).map(i64::unsigned_abs),
        )
    }

    /// Clés de ce PC (fiches qui ne viennent pas de pairs) et leur nombre de
    /// fiches transmissibles.
    pub fn own_publishers(&self) -> rusqlite::Result<Vec<(String, u64)>> {
        let mut stmt = self.db.prepare(
            "SELECT publisher, COUNT(*) FROM fiches
             WHERE origin != 'pair' AND demo = 0
             GROUP BY publisher",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.unsigned_abs()))
        })?;
        Ok(rows.filter_map(Result::ok).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn garde_le_meilleur_tampon() {
        let c = Catalogue::in_memory().unwrap();
        let key = veldra_core::Identity::generate().public_key_hex();
        assert_eq!(c.key_work(&key).unwrap(), None);
        // Un tampon sans valeur n'est pas gardé.
        let faible = (0..)
            .find(|n| veldra_core::key_work::bits(&key, *n) == 0)
            .unwrap();
        assert_eq!(c.record_key_work(&key, faible).unwrap(), 0);
        assert_eq!(c.key_work(&key).unwrap(), None);
        let bon = veldra_core::key_work::mine(&key, 10).unwrap();
        let bits = c.record_key_work(&key, bon).unwrap();
        assert!(bits >= 10);
        let moins_bon = veldra_core::key_work::mine(&key, 2).unwrap();
        if veldra_core::key_work::bits(&key, moins_bon) < bits {
            assert_eq!(c.record_key_work(&key, moins_bon).unwrap(), bits);
            assert_eq!(c.key_work(&key).unwrap(), Some((bon, bits)));
        }
        let page = c.key_works_for([key.as_str(), "inconnue"]);
        assert_eq!(page.len(), 1);
        assert_eq!(page[&key], bon);
    }
}
