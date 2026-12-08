//! Ce que les alertes par mot-clé lisent du catalogue : les fiches arrivées
//! depuis une date dont le titre contient tous les mots, avec en option une
//! catégorie et une qualité (mêmes motifs que le panneau « Filtres »).

use rusqlite::types::Value;

use super::filters::{push, Advanced};
use super::Catalogue;

/// Fiche trouvée par une alerte.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AlertHit {
    pub id: String,
    pub title: String,
    pub publisher: String,
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl Catalogue {
    /// Au plus `limit` fiches arrivées après `since`, les plus récentes
    /// d'abord. `words` : 1 à 8 mots, tous dans le titre.
    pub fn alert_hits(
        &self,
        words: &[String],
        category: Option<&str>,
        quality: Option<&str>,
        since: u64,
        limit: u32,
    ) -> rusqlite::Result<Vec<AlertHit>> {
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let mut filters = vec!["f.added_at > ?".to_owned()];
        let mut args: Vec<Value> = vec![(since as i64).into()];
        for w in words.iter().take(8) {
            filters.push("f.title LIKE ? ESCAPE '\\'".into());
            args.push(format!("%{}%", escape_like(w)).into());
        }
        if let Some(c) = category {
            filters.push("f.category = ?".into());
            args.push(c.to_owned().into());
        }
        if let Some(q) = quality {
            let a = Advanced {
                quality: vec![q.to_owned()],
                ..Advanced::default()
            };
            push(&a, since, &mut filters, &mut args);
        }
        args.push(i64::from(limit).into());
        let sql = format!(
            "SELECT f.id, f.title, f.publisher FROM fiches f WHERE {}
             ORDER BY f.added_at DESC LIMIT ?",
            filters.join(" AND ")
        );
        let mut stmt = self.db.prepare(&sql)?;
        let rows = stmt.query_map(rusqlite::params_from_iter(args), |r| {
            Ok(AlertHit {
                id: r.get(0)?,
                title: r.get(1)?,
                publisher: r.get(2)?,
            })
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trouve_les_fiches_qui_ont_tous_les_mots() {
        let cat = Catalogue::in_memory().unwrap();
        cat.insert_bare_for_test("a", "Dune Part Two 2160p", "k1", "x", 100);
        cat.insert_bare_for_test("b", "Dune 1984", "k1", "x", 200);
        cat.insert_bare_for_test("c", "Dune Part Two 1080p", "k1", "x", 50);
        let words = vec!["dune".to_owned(), "two".to_owned()];
        let hits = cat.alert_hits(&words, None, None, 60, 10).unwrap();
        assert_eq!(
            hits.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
            ["a"]
        );
        let all = cat
            .alert_hits(&["dune".to_owned()], Some("film"), None, 0, 10)
            .unwrap();
        assert_eq!(all.len(), 3);
        assert!(cat
            .alert_hits(&["dune".to_owned()], Some("jeu"), None, 0, 10)
            .unwrap()
            .is_empty());
        let pct = cat
            .alert_hits(&["%".to_owned()], None, None, 0, 10)
            .unwrap();
        assert!(pct.is_empty());
    }
}
