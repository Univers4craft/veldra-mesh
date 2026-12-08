//! Même fichier publié plusieurs fois : des fiches de partageurs différents
//! (ou des republications) dont le torrent a le même nom et la même taille.
//! Le catalogue n'en montre qu'une carte, celle de la copie la mieux
//! partagée (le moins douteux, puis le plus de sources, puis la plus
//! ancienne), avec « ×N » ; la fiche liste toutes les copies.
//!
//! Les essaims ne sont pas fusionnés (le moteur ne sait pas le faire) :
//! c'est un regroupement d'affichage seulement.

use rusqlite::params;
use serde::Serialize;

use super::{fingerprint_hex, reputation, Catalogue};

/// Sources vues pour la fiche `x` (0 si jamais relevée).
macro_rules! peers_of {
    ($x:literal) => {
        concat!(
            "coalesce((SELECT max(t.peers) FROM fiche_hashes h JOIN torrent_health t ON t.hash = h.hash WHERE h.id = ",
            $x,
            ".id), 0)"
        )
    };
}

/// Fiches `g` qui sont une copie de `f` (même nom de torrent, même taille),
/// encore affichées. À compléter par une condition sur `g`.
const SAME_AS_F: &str = "SELECT 1 FROM fiches g JOIN fiche_search gs ON gs.id = g.id
     WHERE f.size_bytes > 0 AND g.size_bytes = f.size_bytes AND g.id != f.id
       AND gs.name != '' AND gs.name = (SELECT name FROM fiche_search WHERE id = f.id)
       AND g.id NOT IN (SELECT id FROM hidden_fiches)";

/// Condition du catalogue : `f` n'est pas une copie moins bonne qu'une
/// autre. Prend un paramètre : le seuil des partageurs douteux.
pub(super) fn hide_lesser_sql() -> String {
    format!(
        "NOT EXISTS ({SAME_AS_F}
           AND g.id NOT IN (SELECT id FROM fiches_reputation WHERE score <= ?)
           AND ({pg} > {pf} OR ({pg} = {pf} AND (g.added_at < f.added_at
                OR (g.added_at = f.added_at AND g.id < f.id)))))",
        pg = peers_of!("g"),
        pf = peers_of!("f"),
    )
}

/// Nombre de copies de `f`, elle comprise (colonne de la grille).
pub(super) fn count_sql() -> String {
    format!("(SELECT COUNT(*) + 1 FROM ({SAME_AS_F}))")
}

pub(super) fn doubtful_arg() -> rusqlite::types::Value {
    reputation::DOUBTFUL.into()
}

/// Une copie, pour la fiche.
#[derive(Debug, Serialize, PartialEq)]
pub struct Copy {
    pub id: String,
    pub publisher_name: String,
    pub publisher_fingerprint: String,
    pub origin: String,
    pub size_bytes: u64,
    /// Sources vues au dernier relevé, `None` si jamais relevée.
    pub peers: Option<u32>,
    /// « fiable », « neutre », « nouveau », « douteux » ou « pieges ».
    pub rank: &'static str,
    /// La copie que le catalogue montre.
    pub chosen: bool,
}

impl Catalogue {
    /// Toutes les copies du fichier de la fiche `id` (elle comprise), la
    /// copie montrée en premier. Vide s'il n'y en a qu'une.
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
                // Le `?` de `hide_lesser_sql`, plus haut dans la requête, est le n° 1.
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
    fn regroupe_le_meme_fichier() {
        let cat = Catalogue::in_memory().unwrap();
        add(&cat, "a", "Nosferatu.1922.1080p", 1000, 10);
        add(&cat, "b", "Nosferatu.1922.1080p", 1000, 20);
        add(&cat, "c", "Nosferatu.1922.1080p", 999, 30);
        add(&cat, "d", "Metropolis", 1000, 5);
        let copies = cat.copies_of("b").unwrap();
        assert_eq!(copies.len(), 2);
        // Sans relevé de santé : la plus ancienne est montrée.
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
