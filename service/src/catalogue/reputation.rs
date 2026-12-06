//! Réputation des partageurs, calculée sur ce PC seulement (issue #29).
//!
//! Aucun serveur, aucune note envoyée à qui que ce soit : chaque Veldra
//! juge les clés de publication d'après ce qu'il a lui-même constaté.
//!
//! - **Pièges** : un de ses torrents, présenté comme autre chose qu'un
//!   logiciel ou un jeu, contenait un programme (`.exe`, `.scr`, `.lnk`…,
//!   voir `torrent::executables`). Une seule fois suffit.
//! - **Douteux** : au moins `DEAD_MIN` fiches, et presque toutes mortes
//!   (aucune source sur le DHT, voir `health`).
//! - **Nouveau** : clé vue pour la première fois sur ce PC il y a moins de
//!   `NEW_FOR`. Une date de publication peut être antidatée par son auteur ;
//!   celle-ci est notée ici, à la réception.
//! - **Établi** : clé connue depuis `SETTLED_AFTER`, avec au moins
//!   `SETTLED_MIN` fiches dont la plupart vivantes.
//!
//! Effet : un badge sur la fiche, et Réglages › Catalogue choisit ce qui
//! est caché (pièges par défaut, ou pièges et douteux, ou rien). Les fiches
//! de l'utilisateur et d'Archive.org ne sont jamais cachées. La suite
//! (avis signés #16, masquages des contacts) viendra s'ajouter ici.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::Catalogue;

pub const NEW_FOR: u64 = 2 * 24 * 3600;
pub const SETTLED_AFTER: u64 = 30 * 24 * 3600;
pub const SETTLED_MIN: u32 = 10;
pub const DEAD_MIN: u32 = 5;
/// Part de fiches mortes (sur 100) au-delà de laquelle une clé est douteuse.
pub const DEAD_PERCENT: u32 = 80;

/// Rang servant à cacher : 0 rien à signaler, 2 douteux, 3 pièges.
pub const RANK_DOUBTFUL: u8 = 2;
pub const RANK_TRAP: u8 = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Reputation {
    /// « piege », « douteux », « nouveau », « etabli » ou « normal ».
    pub level: &'static str,
    /// Première réception d'une fiche de cette clé sur ce PC.
    pub first_seen: Option<u64>,
    pub fiches: u32,
    /// Fiches cachées parce que leur torrent est mort.
    pub dead: u32,
    /// Torrents piégés (programme dans un film, une série…).
    pub traps: u32,
}

/// Niveau d'après les constats (fonction pure, testée à part).
pub fn level(
    first_seen: Option<u64>,
    fiches: u32,
    dead: u32,
    traps: u32,
    now: u64,
) -> &'static str {
    let age = first_seen.map(|t| now.saturating_sub(t));
    if traps > 0 {
        "piege"
    } else if fiches >= DEAD_MIN && dead * 100 >= fiches * DEAD_PERCENT {
        "douteux"
    } else if age.is_none_or(|a| a < NEW_FOR) {
        "nouveau"
    } else if age.is_some_and(|a| a >= SETTLED_AFTER) && fiches >= SETTLED_MIN && dead * 2 < fiches
    {
        "etabli"
    } else {
        "normal"
    }
}

pub fn rank(level: &str) -> u8 {
    match level {
        "piege" => RANK_TRAP,
        "douteux" => RANK_DOUBTFUL,
        _ => 0,
    }
}

/// Rang à partir duquel le catalogue cache, d'après le réglage.
pub fn hide_from(setting: &str) -> Option<u8> {
    match setting {
        "aucun" => None,
        "douteux" => Some(RANK_DOUBTFUL),
        _ => Some(RANK_TRAP),
    }
}

impl Catalogue {
    pub(super) fn init_reputation(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS key_seen (
                 publisher TEXT PRIMARY KEY,
                 first_at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS exe_traps (
                 hash TEXT PRIMARY KEY,
                 at INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS publisher_levels (
                 publisher TEXT PRIMARY KEY,
                 rank INTEGER NOT NULL
             ) WITHOUT ROWID;",
        )?;
        // Clés déjà présentes avant cette version : leur plus ancienne fiche
        // (jamais dans le futur) tient lieu de première réception.
        self.db.execute(
            "INSERT OR IGNORE INTO key_seen (publisher, first_at)
             SELECT publisher, MIN(MIN(published_at), unixepoch()) FROM fiches GROUP BY publisher",
            [],
        )?;
        Ok(())
    }

    /// Note la première réception d'une clé (appelé à chaque fiche reçue).
    pub(super) fn note_key(
        tx: &rusqlite::Transaction,
        publisher: &str,
        now: u64,
    ) -> rusqlite::Result<()> {
        tx.execute(
            "INSERT OR IGNORE INTO key_seen (publisher, first_at) VALUES (?1, ?2)",
            params![publisher, now as i64],
        )?;
        Ok(())
    }

    /// Un torrent annoncé comme film, série… contenait un programme : ses
    /// partageurs passent aussitôt en « pièges ».
    pub fn record_trap(&self, hash: &str, now: u64) -> rusqlite::Result<()> {
        let hash = hash.to_lowercase();
        self.db.execute(
            "INSERT OR IGNORE INTO exe_traps (hash, at) VALUES (?1, ?2)",
            params![hash, now as i64],
        )?;
        let publishers: Vec<String> = {
            let mut stmt = self.db.prepare(
                "SELECT DISTINCT f.publisher FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                 WHERE h.hash = ?1 AND f.origin NOT IN ('moi', 'archive')",
            )?;
            let rows = stmt.query_map([&hash], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        for p in publishers {
            self.db.execute(
                "INSERT OR REPLACE INTO publisher_levels (publisher, rank) VALUES (?1, ?2)",
                params![p, RANK_TRAP],
            )?;
        }
        Ok(())
    }

    /// Constats et niveau d'une clé.
    pub fn reputation(&self, publisher: &str, now: u64) -> rusqlite::Result<Reputation> {
        let first_seen: Option<i64> = self
            .db
            .query_row(
                "SELECT first_at FROM key_seen WHERE publisher = ?1",
                [publisher],
                |r| r.get(0),
            )
            .optional()?;
        let (fiches, dead, traps): (u32, u32, u32) = self.db.query_row(
            "SELECT COUNT(*),
                    (SELECT COUNT(*) FROM fiches f JOIN hidden_fiches h ON h.id = f.id
                     WHERE f.publisher = ?1),
                    (SELECT COUNT(DISTINCT t.hash) FROM exe_traps t
                     JOIN fiche_hashes h ON h.hash = t.hash JOIN fiches f ON f.id = h.id
                     WHERE f.publisher = ?1)
             FROM fiches WHERE publisher = ?1",
            [publisher],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let first_seen = first_seen.map(|t| t.max(0) as u64);
        Ok(Reputation {
            level: level(first_seen, fiches, dead, traps, now),
            first_seen,
            fiches,
            dead,
            traps,
        })
    }

    /// Recalcule les rangs de toutes les clés (fiches mortes changées,
    /// pièges vus). Seules les clés à cacher sont gardées dans la table.
    pub fn refresh_reputation(&self, now: u64) -> rusqlite::Result<usize> {
        let rows: Vec<(String, Option<i64>, u32, u32, u32)> = {
            let mut stmt = self.db.prepare(
                "SELECT f.publisher, k.first_at, COUNT(*),
                        SUM(f.id IN (SELECT id FROM hidden_fiches)),
                        (SELECT COUNT(DISTINCT t.hash) FROM exe_traps t
                         JOIN fiche_hashes h ON h.hash = t.hash JOIN fiches g ON g.id = h.id
                         WHERE g.publisher = f.publisher)
                 FROM fiches f LEFT JOIN key_seen k ON k.publisher = f.publisher
                 WHERE f.origin NOT IN ('moi', 'archive')
                 GROUP BY f.publisher",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM publisher_levels", [])?;
        let mut flagged = 0;
        for (publisher, first, fiches, dead, traps) in rows {
            let first = first.map(|t| t.max(0) as u64);
            let r = rank(level(first, fiches, dead, traps, now));
            if r > 0 {
                tx.execute(
                    "INSERT INTO publisher_levels (publisher, rank) VALUES (?1, ?2)",
                    params![publisher, r],
                )?;
                flagged += 1;
            }
        }
        tx.commit()?;
        Ok(flagged)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 3600;

    /// Fiche signée par une clé neuve, avec un lien magnet d'empreinte `hash`.
    fn add(c: &Catalogue, title: &str, hash: char, at: u64) -> String {
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let id = veldra_core::Identity::generate();
        let mut body = sample.body.clone();
        body.title = title.into();
        body.tags.clear();
        body.publisher = id.public_key_hex();
        body.published_at = at;
        body.magnet = Some(format!(
            "magnet:?xt=urn:btih:{}&dn=x",
            hash.to_string().repeat(40)
        ));
        let fiche = body.sign(&id).unwrap();
        c.insert(&fiche, "pair").unwrap();
        fiche.id()
    }
    const NOW: u64 = 1_800_000_000;

    #[test]
    fn niveaux() {
        assert_eq!(level(Some(NOW - 100 * DAY), 50, 0, 1, NOW), "piege");
        assert_eq!(level(Some(NOW - 100 * DAY), 10, 9, 0, NOW), "douteux");
        assert_eq!(level(Some(NOW - 100 * DAY), 4, 4, 0, NOW), "normal");
        assert_eq!(level(Some(NOW - DAY), 3, 0, 0, NOW), "nouveau");
        assert_eq!(level(None, 3, 0, 0, NOW), "nouveau");
        assert_eq!(level(Some(NOW - 40 * DAY), 12, 2, 0, NOW), "etabli");
        assert_eq!(level(Some(NOW - 10 * DAY), 12, 2, 0, NOW), "normal");
        assert_eq!(rank("piege"), RANK_TRAP);
        assert_eq!(rank("nouveau"), 0);
        assert_eq!(hide_from("aucun"), None);
        assert_eq!(hide_from("douteux"), Some(RANK_DOUBTFUL));
        assert_eq!(hide_from("n'importe quoi"), Some(RANK_TRAP));
    }

    #[test]
    fn un_piege_cache_tout_le_partageur() {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let now = crate::import::text::now();
        let a = add(&c, "Film piégé", 'a', now - 10);
        let b = add(&c, "Autre", 'b', now - 10);
        let publisher_a = c.get(&a).unwrap().unwrap().fiche.body.publisher;
        assert_eq!(c.reputation(&publisher_a, now).unwrap().level, "nouveau");
        c.record_trap(&"a".repeat(40), now).unwrap();
        let r = c.reputation(&publisher_a, now).unwrap();
        assert_eq!((r.level, r.traps, r.fiches), ("piege", 1, 1));
        let search = |hide: Option<u8>| {
            let q = crate::catalogue::SearchQuery {
                limit: 50,
                hide_rank: hide,
                ..Default::default()
            };
            c.search(&q)
                .unwrap()
                .items
                .into_iter()
                .map(|i| i.id)
                .collect::<Vec<_>>()
        };
        assert!(!search(Some(RANK_TRAP)).contains(&a));
        assert!(search(Some(RANK_TRAP)).contains(&b));
        assert!(search(None).contains(&a));
        // Le recalcul garde le piège.
        c.refresh_reputation(now).unwrap();
        assert!(!search(Some(RANK_TRAP)).contains(&a));
    }
}
