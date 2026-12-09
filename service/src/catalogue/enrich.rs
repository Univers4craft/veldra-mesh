//! Requêtes pour compléter le catalogue : fiches qui manquent
//! d'informations (affiche, résumé…), déjà cherchées, catégories peu fournies.

use rusqlite::params;
use veldra_core::listing::Listing;

use super::Catalogue;

/// Provenance des fiches à compléter (voir `Catalogue::missing_info`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Todo {
    Imports,
    Folders,
    Peers,
}

impl Catalogue {
    pub(super) fn init_enrich(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS enrich_tried (source TEXT PRIMARY KEY, at INTEGER NOT NULL);",
        )?;
        // Version de l'algorithme qui a cherché (absente : première version).
        let _ = self.db.execute(
            "ALTER TABLE enrich_tried ADD COLUMN version INTEGER NOT NULL DEFAULT 1",
            [],
        );
        Ok(())
    }

    /// Films et séries à chercher sur TMDB, selon leur provenance :
    /// - `Todo::Imports` : imports signés par ce PC (Archive.org, flux RSS) ;
    /// - `Todo::Folders` : torrents publics des dossiers de .torrent et
    ///   torrents publiés depuis la seedbox ;
    /// - `Todo::Peers` : fiches d'autres éditeurs sans complément connu.
    ///
    /// Une fiche est reprise si elle n'a jamais été cherchée, si elle l'a été
    /// par une version plus ancienne de l'algorithme, ou avant `retry_before`.
    /// Les fiches sans rien passent en premier ; celles d'un rescan complet
    /// (voir `rescan`) passent après toutes les autres.
    pub fn missing_info(
        &self,
        todo: Todo,
        limit: u32,
        version: u32,
        retry_before: u64,
    ) -> rusqlite::Result<Vec<(Listing, String)>> {
        self.init_enrich()?;
        let which = match todo {
            Todo::Imports => "origin NOT IN ('pair', 'moi')",
            Todo::Folders => {
                "origin = 'moi' AND (source LIKE '%:dossier:%' OR source LIKE '%:seedbox:%')"
            }
            Todo::Peers => "origin = 'pair' AND id NOT IN (SELECT fiche_id FROM complements)",
        };
        let sql = format!(
            "SELECT json, origin FROM fiches
             WHERE category IN ('film', 'serie') AND demo = 0 AND {which}
               AND (has_image = 0 OR NOT EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc))
               AND source IS NOT NULL
               AND source NOT IN (SELECT source FROM enrich_tried
                                  WHERE version >= ?2 AND at >= ?3)
             ORDER BY EXISTS (SELECT 1 FROM rescan_items r WHERE r.src = fiches.source) ASC,
                      has_image + EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc) ASC,
                      published_at DESC
             LIMIT ?1"
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map(params![limit, version, retry_before as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(json, origin)| Some((serde_json::from_str(&json).ok()?, origin)))
            .collect())
    }

    /// Fiches de dossier de .torrent publiées par `publisher` et déjà
    /// complétées par TMDB avec une version plus ancienne de la recherche :
    /// leur correspondance mérite d'être vérifiée.
    pub fn enriched_folder_listings(
        &self,
        publisher: &str,
        limit: u32,
        version: u32,
    ) -> rusqlite::Result<Vec<(Listing, String)>> {
        self.init_enrich()?;
        let mut stmt = self.db.prepare(
            "SELECT json, origin FROM fiches
             WHERE publisher = ?1 AND source LIKE '%:dossier:%'
               AND json_extract(json, '$.external_ids.tmdb') IS NOT NULL
               AND source NOT IN (SELECT source FROM enrich_tried WHERE version >= ?3)
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![publisher, limit, version], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(json, origin)| Some((serde_json::from_str(&json).ok()?, origin)))
            .collect())
    }

    /// Films et séries sans affiche ou sans résumé (complément compris).
    pub fn count_missing_info(&self) -> rusqlite::Result<u32> {
        self.db.query_row(
            "SELECT COUNT(*) FROM fiches f
             WHERE category IN ('film', 'serie') AND demo = 0
               AND (has_image = 0 OR NOT EXISTS (SELECT 1 FROM fiche_search s WHERE s.id = f.id AND s.has_desc))
               AND id NOT IN (SELECT fiche_id FROM complements)",
            [],
            |r| r.get(0),
        )
    }

    /// Nombre de fiches par catégorie (suggestions de sources).
    pub fn category_counts(&self) -> rusqlite::Result<std::collections::HashMap<String, u32>> {
        let mut stmt = self
            .db
            .prepare("SELECT category, COUNT(*) FROM fiches GROUP BY category")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// Note qu'une fiche a été cherchée (trouvée ou non) par cette version
    /// de l'algorithme.
    pub fn mark_tried(&self, source: &str, at: u64, version: u32) -> rusqlite::Result<()> {
        self.init_enrich()?;
        self.db.execute(
            "INSERT OR REPLACE INTO enrich_tried (source, at, version) VALUES (?1, ?2, ?3)",
            params![source, at as i64, version],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::source_key;

    fn listing(id: &Identity, title: &str, description: &str) -> Listing {
        ListingBody {
            version: FORMAT_VERSION,
            category: Category::Film,
            title: title.into(),
            year: None,
            description: description.into(),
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
    fn listings_to_complete() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let empty = listing(&id, "Vide", "");
        c.insert(&empty, "archive").unwrap();
        c.insert(&listing(&id, "Résumé", "Un film."), "archive")
            .unwrap();
        c.insert(&listing(&id, "Pair", ""), "pair").unwrap();
        let todo = c.missing_info(Todo::Imports, 10, 2, 100).unwrap();
        let titles: Vec<_> = todo.iter().map(|(f, _)| f.body.title.as_str()).collect();
        assert_eq!(titles, ["Vide", "Résumé"]);
        let peers = c.missing_info(Todo::Peers, 10, 2, 100).unwrap();
        assert_eq!(peers.len(), 1);
        // Cherchée par cette version, récemment : plus reprise.
        c.mark_tried(&source_key(&empty).unwrap(), 150, 2).unwrap();
        assert_eq!(c.missing_info(Todo::Imports, 10, 2, 100).unwrap().len(), 1);
        // Nouvelle version de l'algorithme : reprise.
        assert_eq!(c.missing_info(Todo::Imports, 10, 3, 100).unwrap().len(), 2);
        // Échec trop ancien (avant la date de nouvel essai) : reprise.
        assert_eq!(c.missing_info(Todo::Imports, 10, 2, 200).unwrap().len(), 2);
    }
}
