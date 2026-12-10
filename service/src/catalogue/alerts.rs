//! What keyword alerts read from the catalogue: listings that arrived
//! since a date whose title contains all the words, optionally with a
//! category and a quality (same patterns as the "Filters" panel).

use rusqlite::types::Value;

use super::filters::{push, Advanced};
use super::Catalogue;

/// Listing found by an alert.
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
    /// At most `limit` listings that arrived after `since`, most recent
    /// first. `words`: 1 to 8 words, all in the title.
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
    fn finds_listings_with_all_words() {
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
