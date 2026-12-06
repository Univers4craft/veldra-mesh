//! Recherche servie aux autres Veldra (voir `crate::recherche`) : les mêmes
//! fiches que celles qu'on transmet au relevé (ni démonstration, ni fiche
//! étiquetée « prive »), trouvées par l'index plein texte.

use rusqlite::params;
use veldra_core::fiche::{Category, Fiche};

use super::{fts_query, Catalogue};

impl Catalogue {
    /// Fiches transmissibles qui répondent à `query`, les plus récentes
    /// d'abord, au plus `limit`. Les torrents jugés morts (voir `health`)
    /// ne sont pas proposés.
    pub fn search_public(
        &self,
        query: &str,
        category: Option<Category>,
        limit: u32,
    ) -> rusqlite::Result<Vec<Fiche>> {
        let Some(fts) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let mut stmt = self.db.prepare_cached(
            "SELECT f.json FROM fiches f
             WHERE f.demo = 0
               AND f.id IN (SELECT id FROM fiches_fts WHERE fiches_fts MATCH ?1)
               AND (?2 IS NULL OR f.category = ?2)
               AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags') WHERE value = 'prive')
               AND f.id NOT IN (SELECT id FROM hidden_fiches)
             ORDER BY f.published_at DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![fts, category.map(|c| c.as_str().to_owned()), limit],
            |r| r.get::<_, String>(0),
        )?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|json| serde_json::from_str(&json).ok())
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_recherche_publique_trouve_et_borne() {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let all = c.since(0, 1000).unwrap();
        let (_, sample) = &all[0];
        let word = sample
            .body
            .title
            .split(|ch: char| !ch.is_alphanumeric())
            .find(|w| w.len() > 3)
            .unwrap()
            .to_owned();
        let found = c.search_public(&word, None, 100).unwrap();
        assert!(found.iter().any(|f| f.id() == sample.id()));
        assert!(c.search_public(&word, None, 0).unwrap().is_empty());
        assert!(c.search_public("", None, 100).unwrap().is_empty());
        assert!(c
            .search_public("zzzzqqqqxxxx", None, 100)
            .unwrap()
            .is_empty());
    }
}
