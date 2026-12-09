//! Notes et avis sur les fiches (voir `veldra_core::review`) : rangés à
//! part, transmis aux pairs comme les compléments, et regroupés à
//! l'affichage pour chaque fiche.
//!
//! Garde-fous, sans serveur pour modérer :
//! - chaque avis est signé ; un seul avis par auteur et par torrent ;
//! - pas d'avis sur ses propres partages ;
//! - un nombre limité de nouveaux avis par auteur et par jour, et d'auteurs
//!   par torrent ;
//! - un partageur masqué (Réglages › Catalogue) l'est aussi pour ses avis.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;
use veldra_core::review::Review;

use super::{fingerprint_hex, Catalogue};

/// Avance d'horloge tolérée sur la date d'un avis.
const MAX_CLOCK_SKEW: u64 = 24 * 3600;
/// Avis d'autres PC reçus par auteur en une journée, et gardés au total.
const PER_AUTHOR_DAY: i64 = 50;
const PER_AUTHOR: i64 = 3000;
/// Auteurs différents gardés par torrent.
const PER_TARGET: i64 = 300;
const DAY: i64 = 24 * 3600;
/// Avis montrés sur une fiche (les plus récents).
const SHOWN: usize = 100;

/// Moyenne des notes d'une fiche, pour la liste du catalogue.
#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
pub struct Rating {
    pub average: f32,
    pub count: u32,
}

/// Un avis tel qu'affiché sur la fiche.
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewView {
    pub author: String,
    pub author_name: String,
    pub author_fingerprint: String,
    pub rating: u8,
    pub text: String,
    pub written_at: u64,
    pub mine: bool,
}

/// Les avis d'une fiche.
#[derive(Debug, Serialize, PartialEq)]
pub struct ReviewBoard {
    /// Ce que vise un nouvel avis ; `None` si la fiche est introuvable.
    pub target: Option<String>,
    /// Faux pour ses propres partages.
    pub can_review: bool,
    pub rating: Option<Rating>,
    /// Nombre d'avis par note, de 1 à 5 étoiles.
    pub stars: [u32; 5],
    pub mine: Option<ReviewView>,
    pub items: Vec<ReviewView>,
}

impl Catalogue {
    pub(super) fn init_reviews(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS reviews (
                 target TEXT NOT NULL,
                 author TEXT NOT NULL,
                 written_at INTEGER NOT NULL,
                 rating INTEGER NOT NULL,
                 received_at INTEGER NOT NULL,
                 mine INTEGER NOT NULL DEFAULT 0,
                 json TEXT NOT NULL,
                 PRIMARY KEY (target, author)
             );
             CREATE INDEX IF NOT EXISTS reviews_author ON reviews(author, received_at);",
        )
    }

    /// Ce que vise un avis sur la fiche `id` : son torrent, sinon la fiche.
    pub fn review_target(&self, id: &str) -> rusqlite::Result<Option<String>> {
        let hash: Option<String> = self
            .db
            .query_row(
                "SELECT hash FROM fiche_hashes WHERE id = ?1 ORDER BY hash LIMIT 1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        if hash.is_some() {
            return Ok(hash);
        }
        let exists: bool = self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )?;
        Ok(exists.then(|| id.to_owned()))
    }

    /// Le torrent ou la fiche `target` est-il au catalogue, et est-ce un
    /// partage de ce PC (fichiers de l'utilisateur) ?
    ///
    /// Seuls les partages comptent : les fiches importées (archive.org,
    /// sources) sont aussi signées par la clé de partage, chez chacun, et
    /// l'utilisateur doit pouvoir les noter. Pour les avis reçus, rien ne
    /// distingue un partage d'un import chez l'auteur : la règle ne vaut
    /// donc que sur ce PC (une seconde clé la contournerait de toute façon).
    fn target_state(&self, target: &str) -> rusqlite::Result<(bool, bool)> {
        self.db.query_row(
            "SELECT COUNT(*) > 0, COALESCE(MAX(f.origin = ?2), 0) FROM fiches f
             WHERE f.id = ?1 OR f.id IN (SELECT id FROM fiche_hashes WHERE hash = ?1)",
            params![target, crate::shares::ORIGIN],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
    }

    /// Range un avis vérifié. `mine` : écrit sur ce PC (gardé même si la
    /// fiche quitte le catalogue, et hors des limites par auteur).
    pub fn insert_review(&self, review: &Review, now: u64, mine: bool) -> Result<bool, String> {
        review.verify().map_err(|e| e.to_string())?;
        let b = &review.body;
        let err = |e: rusqlite::Error| e.to_string();
        if b.written_at > now + MAX_CLOCK_SKEW || self.is_masked(&b.author).map_err(err)? {
            return Ok(false);
        }
        let (known, own) = self.target_state(&b.target).map_err(err)?;
        if own && mine {
            return Err("Vous ne pouvez pas noter vos propres partages.".into());
        }
        if !known && !mine {
            return Ok(false);
        }
        let existing: Option<i64> = self
            .db
            .query_row(
                "SELECT written_at FROM reviews WHERE target = ?1 AND author = ?2",
                params![b.target, b.author],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if existing.is_some_and(|at| at >= b.written_at as i64) {
            return Ok(false);
        }
        if !mine {
            let (today, total): (i64, i64) = self
                .db
                .query_row(
                    "SELECT COUNT(*) FILTER (WHERE received_at > ?2), COUNT(*)
                     FROM reviews WHERE author = ?1",
                    params![b.author, now as i64 - DAY],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(err)?;
            if today >= PER_AUTHOR_DAY || (existing.is_none() && total >= PER_AUTHOR) {
                return Ok(false);
            }
            if existing.is_none() {
                let others: i64 = self
                    .db
                    .query_row(
                        "SELECT COUNT(*) FROM reviews WHERE target = ?1",
                        [&b.target],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                if others >= PER_TARGET {
                    return Ok(false);
                }
            }
        }
        let json = serde_json::to_string(review).map_err(|e| e.to_string())?;
        // REPLACE donne une nouvelle ligne : le curseur des pairs la revoit.
        self.db
            .execute(
                "INSERT OR REPLACE INTO reviews
                     (target, author, written_at, rating, received_at, mine, json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    b.target,
                    b.author,
                    b.written_at as i64,
                    b.rating,
                    now as i64,
                    mine,
                    json
                ],
            )
            .map_err(err)?;
        Ok(true)
    }

    /// Date du dernier avis de `author` sur `target`.
    pub fn review_written_at(&self, target: &str, author: &str) -> rusqlite::Result<Option<u64>> {
        self.db
            .query_row(
                "SELECT written_at FROM reviews WHERE target = ?1 AND author = ?2",
                params![target, author],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .map(|at| at.map(|at| at.max(0) as u64))
    }

    /// Avis transmissibles après le curseur `after` (numéro de ligne),
    /// retraits compris.
    pub fn reviews_since(&self, after: i64, limit: u32) -> rusqlite::Result<Vec<(i64, Review)>> {
        let mut stmt = self.db.prepare(
            "SELECT rowid, json FROM reviews WHERE rowid > ?1 ORDER BY rowid ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after, limit], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
        })?;
        Ok(rows
            .filter_map(|r| r.ok())
            .filter_map(|(row, json)| Some((row, serde_json::from_str(&json).ok()?)))
            .collect())
    }

    /// Les avis de la fiche `id`, vus par l'auteur `me`.
    pub fn reviews_of(&self, id: &str, me: &str) -> rusqlite::Result<ReviewBoard> {
        let target = self.review_target(id)?;
        let can_review = match &target {
            Some(t) => !self.target_state(t)?.1,
            None => false,
        };
        let mut stmt = self.db.prepare(
            "SELECT author, rating, written_at, json FROM reviews
             WHERE rating > 0 AND (target = ?1
                 OR target IN (SELECT hash FROM fiche_hashes WHERE id = ?1))
             ORDER BY written_at DESC",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, u8>(1)?,
                r.get::<_, i64>(2)?,
                r.get::<_, String>(3)?,
            ))
        })?;
        // Un auteur peut avoir noté deux torrents de la même fiche (fiche
        // refaite) : seul son avis le plus récent compte.
        let mut seen = std::collections::HashSet::new();
        let mut stars = [0u32; 5];
        let mut items = Vec::new();
        let mut mine = None;
        for row in rows {
            let (author, rating, _, json) = row?;
            if !seen.insert(author.clone()) || !(1..=5).contains(&rating) {
                continue;
            }
            let Ok(review) = serde_json::from_str::<Review>(&json) else {
                continue;
            };
            stars[usize::from(rating) - 1] += 1;
            let view = ReviewView {
                author_fingerprint: fingerprint_hex(&author),
                mine: author == me,
                author,
                author_name: review.body.author_name,
                rating,
                text: review.body.text,
                written_at: review.body.written_at,
            };
            if view.mine {
                mine = Some(view);
            } else if items.len() < SHOWN {
                items.push(view);
            }
        }
        let count: u32 = stars.iter().sum();
        let rating = (count > 0).then(|| {
            let sum: u32 = stars.iter().zip(1..).map(|(n, s)| n * s).sum();
            Rating {
                average: sum as f32 / count as f32,
                count,
            }
        });
        Ok(ReviewBoard {
            target,
            can_review,
            rating,
            stars,
            mine,
            items,
        })
    }

    /// Retire les avis reçus dont le torrent et la fiche ont disparu.
    pub(super) fn drop_orphan_reviews(&self) -> rusqlite::Result<usize> {
        self.db.execute(
            "DELETE FROM reviews WHERE mine = 0
               AND target NOT IN (SELECT id FROM fiches)
               AND target NOT IN (SELECT hash FROM fiche_hashes)",
            [],
        )
    }

    /// Retire les avis d'un partageur masqué.
    pub(super) fn drop_reviews_of(&self, author: &str) -> rusqlite::Result<usize> {
        self.db
            .execute("DELETE FROM reviews WHERE author = ?1", [author])
    }
}

/// Expression SQL de la moyenne et du nombre de notes de la fiche `f`, pour
/// la liste du catalogue : « moyenne|nombre », ou NULL sans avis.
pub(super) const RATING_SQL: &str = "(SELECT printf('%.2f|%d', AVG(rating), COUNT(*))
     FROM reviews v WHERE v.rating > 0 AND (v.target = f.id
         OR v.target IN (SELECT hash FROM fiche_hashes h WHERE h.id = f.id))
     HAVING COUNT(*) > 0)";

/// Lit la valeur de `RATING_SQL`.
pub(super) fn parse_rating(value: Option<String>) -> Option<Rating> {
    let (average, count) = value?
        .split_once('|')
        .map(|(a, c)| (a.parse(), c.parse()))?;
    Some(Rating {
        average: average.ok()?,
        count: count.ok()?,
    })
}

#[cfg(test)]
mod tests {
    use veldra_core::review::{ReviewBody, REVIEW_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::testdata;

    fn review(target: &str, key: &Identity, rating: u8, at: u64) -> Review {
        ReviewBody {
            version: REVIEW_VERSION,
            target: target.into(),
            rating,
            text: if rating > 0 {
                "Bon".into()
            } else {
                String::new()
            },
            author: key.public_key_hex(),
            author_name: "alice".into(),
            written_at: at,
        }
        .sign(key)
        .unwrap()
    }

    #[test]
    fn reviews_sorted_grouped_and_bounded() {
        let c = Catalogue::in_memory().unwrap();
        testdata::seed(&c).unwrap();
        c.db.execute_batch("UPDATE fiches SET origin = 'archive'")
            .unwrap();
        let id: String =
            c.db.query_row("SELECT id FROM fiches LIMIT 1", [], |r| r.get(0))
                .unwrap();
        let target = c.review_target(&id).unwrap().unwrap();
        let now = 1_000_000;
        let (alice, bob) = (Identity::generate(), Identity::generate());
        // Fiche inconnue : ignoré s'il vient d'un pair.
        let unknown = review(&"0".repeat(32), &alice, 4, 1);
        assert_eq!(c.insert_review(&unknown, now, false), Ok(false));
        // Date dans le futur : refusé.
        let future = review(&target, &alice, 4, now + 10 * DAY as u64);
        assert_eq!(c.insert_review(&future, now, false), Ok(false));
        // Rangé, puis remplacé par plus récent seulement.
        assert_eq!(
            c.insert_review(&review(&target, &alice, 4, 2), now, false),
            Ok(true)
        );
        assert_eq!(
            c.insert_review(&review(&target, &alice, 2, 1), now, false),
            Ok(false)
        );
        assert_eq!(
            c.insert_review(&review(&target, &bob, 5, 3), now, false),
            Ok(true)
        );
        let board = c.reviews_of(&id, &bob.public_key_hex()).unwrap();
        assert_eq!(
            board.rating,
            Some(Rating {
                average: 4.5,
                count: 2
            })
        );
        assert_eq!(board.stars, [0, 0, 0, 1, 1]);
        assert!(board.mine.is_some() && board.items.len() == 1);
        assert!(board.can_review);
        // La liste du catalogue voit la même moyenne.
        let sql = format!("SELECT {RATING_SQL} FROM fiches f WHERE f.id = ?1");
        let value: Option<String> = c.db.query_row(&sql, [&id], |r| r.get(0)).unwrap();
        assert_eq!(parse_rating(value), board.rating);
        // Retrait : l'avis disparaît, le retrait reste transmissible.
        assert_eq!(
            c.insert_review(&review(&target, &bob, 0, 4), now, false),
            Ok(true)
        );
        let board = c.reviews_of(&id, &bob.public_key_hex()).unwrap();
        assert_eq!(board.rating.unwrap().count, 1);
        assert_eq!(c.reviews_since(0, 10).unwrap().len(), 2);
        // Falsifié : refusé.
        let mut bad = review(&target, &alice, 5, 9);
        bad.body.rating = 1;
        assert!(c.insert_review(&bad, now, false).is_err());
        // Pas d'avis sur ses propres partages (les imports se notent).
        c.db.execute("UPDATE fiches SET origin = 'moi' WHERE id = ?1", [&id])
            .unwrap();
        assert!(!c.reviews_of(&id, "").unwrap().can_review);
        assert!(c
            .insert_review(&review(&target, &alice, 4, 8), now, true)
            .is_err());
        c.db.execute("UPDATE fiches SET origin = 'archive' WHERE id = ?1", [&id])
            .unwrap();
        // Limite par auteur et par jour.
        let carol = Identity::generate();
        let ids: Vec<String> = {
            let mut stmt = c.db.prepare("SELECT id FROM fiches").unwrap();
            let rows = stmt.query_map([], |r| r.get(0)).unwrap();
            rows.map(|r| r.unwrap()).collect()
        };
        let mut kept = 0;
        for f in &ids {
            let t = c.review_target(f).unwrap().unwrap();
            if c.insert_review(&review(&t, &carol, 3, 5), now, false) == Ok(true) {
                kept += 1;
            }
        }
        assert_eq!(kept, ids.len().min(PER_AUTHOR_DAY as usize));
        // Partageur masqué : ses avis partent et ne reviennent plus.
        c.mask_publisher(&alice.public_key_hex(), "alice", now)
            .unwrap();
        // (reste l'avis de Carol)
        let left = c.reviews_of(&id, "").unwrap().rating;
        assert_eq!(
            left,
            Some(Rating {
                average: 3.0,
                count: 1
            })
        );
        assert_eq!(
            c.insert_review(&review(&target, &alice, 4, 20), now, false),
            Ok(false)
        );
        // La fiche disparaît : les avis reçus aussi, les miens restent.
        let mine = review(&target, &bob, 3, 30);
        assert_eq!(c.insert_review(&mine, now, true), Ok(true));
        c.remove_id(&id).unwrap();
        let left: Vec<bool> = {
            let mut stmt =
                c.db.prepare("SELECT mine FROM reviews WHERE target = ?1")
                    .unwrap();
            let rows = stmt.query_map([&target], |r| r.get(0)).unwrap();
            rows.map(|r| r.unwrap()).collect()
        };
        assert_eq!(left, vec![true]);
    }
}
