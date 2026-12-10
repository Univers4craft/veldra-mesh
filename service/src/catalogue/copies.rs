//! Same file published several times: listings from different sharers
//! (or republications) whose torrent has the same name and size.
//! The catalogue shows only one card of them, that of the best
//! shared copy (the least dubious, then the most sources, then the
//! oldest), with "×N"; the listing lists all the copies.
//!
//! Swarms are not merged (the engine cannot do it):
//! it is a display grouping only.

use rusqlite::params;
use serde::Serialize;

use super::{fingerprint_hex, reputation, Catalogue};

use veldra_core::catalogue_sql::SAME_AS_F;

/// Catalogue condition: `f` is not a worse copy than
/// another (see `veldra_core::catalogue_sql`). Takes one parameter: the threshold
/// of dubious sharers.
pub(super) fn hide_lesser_sql() -> String {
    veldra_core::catalogue_sql::hide_lesser()
}

/// Number of copies of `f`, itself included (grid column).
pub(super) fn count_sql() -> String {
    format!("(SELECT COUNT(*) + 1 FROM ({SAME_AS_F}))")
}

pub(super) fn doubtful_arg() -> rusqlite::types::Value {
    reputation::DOUBTFUL.into()
}

/// A copy, for the listing.
#[derive(Debug, Serialize, PartialEq)]
pub struct Copy {
    pub id: String,
    pub publisher_name: String,
    pub publisher_fingerprint: String,
    pub origin: String,
    pub size_bytes: u64,
    /// Sources seen at the last probe, `None` if never probed.
    pub peers: Option<u32>,
    /// "fiable", "neutre", "nouveau", "douteux" or "pieges".
    pub rank: &'static str,
    /// The copy the catalogue shows.
    pub chosen: bool,
}

impl Catalogue {
    /// All the copies of the file of listing `id` (itself included), the
    /// shown copy first. Empty if there is only one.
    pub fn copies_of(&self, id: &str) -> rusqlite::Result<Vec<Copy>> {
        let sql = format!(
            "SELECT f.id, f.publisher, f.publisher_name, f.origin, f.size_bytes,
                    (SELECT max(t.peers) FROM fiche_hashes h JOIN torrent_health t ON t.hash = h.hash
                     WHERE h.id = f.id),
                    {hide}
             FROM fiches f JOIN fiche_search s ON s.id = f.id
             WHERE f.id NOT IN (SELECT id FROM hidden_fiches)
               AND f.size_bytes > 0 AND s.name != ''
               AND f.size_bytes = (SELECT size_bytes FROM fiches WHERE id = ?2)
               AND s.name = (SELECT name FROM fiche_search WHERE id = ?2)
             LIMIT 20",
            hide = hide_lesser_sql(),
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt
            .query_map(params![reputation::DOUBTFUL, id], |r| {
                // The `?` of `hide_lesser_sql`, earlier in the query, is number 1.
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, Option<u32>>(5)?,
                    r.get::<_, bool>(6)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        if rows.len() < 2 {
            return Ok(Vec::new());
        }
        let mut copies = Vec::with_capacity(rows.len());
        for (id, publisher, name, origin, size, peers, chosen) in rows {
            let rank = self.reputation_of(&publisher)?.rank;
            copies.push(Copy {
                id,
                publisher_fingerprint: fingerprint_hex(&publisher),
                publisher_name: name,
                origin,
                size_bytes: size.max(0) as u64,
                peers,
                rank,
                chosen,
            });
        }
        copies.sort_by(|a, b| {
            b.chosen
                .cmp(&a.chosen)
                .then(b.peers.unwrap_or(0).cmp(&a.peers.unwrap_or(0)))
        });
        Ok(copies)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add(cat: &Catalogue, id: &str, name: &str, size: i64, added: i64) {
        cat.insert_bare_for_test(id, name, &"a".repeat(64), "x", added);
        cat.db
            .execute(
                "UPDATE fiches SET size_bytes = ?2 WHERE id = ?1",
                params![id, size],
            )
            .unwrap();
        cat.db
            .execute(
                "INSERT OR REPLACE INTO fiche_search (id, name, has_desc, licence) VALUES (?1, ?2, 0, '')",
                params![id, name.to_lowercase()],
            )
            .unwrap();
    }

    #[test]
    fn groups_the_same_file() {
        let cat = Catalogue::in_memory().unwrap();
        add(&cat, "a", "Nosferatu.1922.1080p", 1000, 10);
        add(&cat, "b", "Nosferatu.1922.1080p", 1000, 20);
        add(&cat, "c", "Nosferatu.1922.1080p", 999, 30);
        add(&cat, "d", "Metropolis", 1000, 5);
        let copies = cat.copies_of("b").unwrap();
        assert_eq!(copies.len(), 2);
        // Without a health probe: the oldest is shown.
        assert_eq!(copies[0].id, "a");
        assert!(copies[0].chosen);
        assert!(!copies[1].chosen);
        assert!(cat.copies_of("c").unwrap().is_empty());
        let visible: Vec<String> = cat
            .db
            .prepare(&format!(
                "SELECT f.id, {} FROM fiches f WHERE {} ORDER BY f.id",
                count_sql(),
                hide_lesser_sql()
            ))
            .unwrap()
            .query_map([reputation::DOUBTFUL], |r| {
                Ok(format!("{}{}", r.get::<_, String>(0)?, r.get::<_, u32>(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(visible, ["a2", "c1", "d1"]);
    }
}
