//! Rescan complet de la base (Réglages › Sources du catalogue) : toutes les
//! fiches incomplètes sont cherchées à nouveau par TMDB et les autres
//! sources d'infos, et les fiches « Autre » de ce PC triées à nouveau, sans
//! attendre le délai de 30 jours.
//!
//! Le rescan ne fait aucune recherche lui-même : il efface les essais déjà
//! notés (`enrich_tried`) des fiches visées, après en avoir gardé une copie,
//! et les passages habituels les reprennent en arrière-plan, après les
//! nouvelles fiches. La liste des fiches visées sert à suivre l'avancement ;
//! annuler remet les essais copiés des fiches pas encore reprises.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::meta::TRIED_PREFIX as META_PREFIX;
use super::Catalogue;
use crate::meta::CLASS_TRIED_PREFIX;

/// Avancement lu par l'interface.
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

/// Fiche sans affiche ou sans résumé.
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

    /// Lance un rescan : note les fiches visées et efface leurs essais.
    /// `mine` : clé de ce PC (tri des fiches « Autre ») ; `with_tmdb` : clé
    /// TMDB présente (sinon les films et séries restent à leur dernier essai
    /// TMDB, que les autres sources attendent). Rend le nombre de fiches.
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
        // Copie des essais effacés, remise en place si le rescan est annulé.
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

    /// Avancement du dernier rescan (`None` : jamais lancé). Lisible depuis
    /// une connexion de lecture.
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
        // Tables pas encore créées (connexion de lecture ouverte avant) : rien.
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

    /// Fiches visées déjà reprises : chaque étape prévue a été refaite
    /// depuis `started`, ou n'a plus lieu d'être (fiche complétée, rangée,
    /// complément reçu, fiche disparue).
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

    /// Clôt le rescan en cours (toutes les fiches reprises, ou passages
    /// terminés) : le chiffre final est gardé, la liste oubliée.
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

    /// Annule le rescan : les fiches pas encore reprises retrouvent leurs
    /// anciens essais, et ne seront plus cherchées avant leur date habituelle.
    pub fn rescan_cancel(&self, now: u64) -> rusqlite::Result<()> {
        self.init_rescan()?;
        let Some(p) = self.rescan_progress()?.filter(Progress::active) else {
            return Ok(());
        };
        let tx = self.db.unchecked_transaction()?;
        // Un essai refait depuis le début du rescan est gardé (OR IGNORE).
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

        // Film (TMDB + autres sources), livre, « Autre » ; pas la fiche complète.
        assert_eq!(c.rescan_begin(&mine, true, 100).unwrap(), 3);
        let p = c.rescan_progress().unwrap().unwrap();
        assert_eq!((p.total, p.done, p.active()), (3, 0, true));
        // Les essais ont été effacés : les passages reprennent ces fiches.
        assert!(!c
            .missing_info(crate::catalogue::Todo::Imports, 10, 5, 0)
            .unwrap()
            .is_empty());

        // Le livre est repris, la fiche « Autre » est rangée en logiciel.
        c.mark_tried(&format!("{META_PREFIX}{sl}"), 120, 3).unwrap();
        c.mark_tried(&format!("{CLASS_TRIED_PREFIX}{sa}"), 120, 2)
            .unwrap();
        assert_eq!(c.rescan_progress().unwrap().unwrap().done, 2);
        // Le film n'est repris que par TMDB : il manque les autres sources.
        c.mark_tried(&sf, 130, 5).unwrap();
        assert_eq!(c.rescan_progress().unwrap().unwrap().done, 2);

        // Annulé : l'essai TMDB refait pendant le rescan est gardé, pas
        // l'ancien.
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
        // Ancien essai remis : la fiche attend de nouveau sa date habituelle.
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
