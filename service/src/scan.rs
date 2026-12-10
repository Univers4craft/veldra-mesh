//! Catalogue scan board ("Scan" tab): for each info source, whether it
//! is running, what it has seen and completed during the current or last
//! pass. These figures stay in memory.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

#[derive(Clone, Default, Serialize)]
pub struct Scanner {
    pub id: &'static str,
    pub running: bool,
    /// The source can work (key present when it requires one).
    pub available: bool,
    pub started_at: u64,
    pub finished_at: u64,
    /// Listings examined during this pass.
    pub seen: u64,
    /// Listings completed (poster, summary, info) during this pass.
    pub updated: u64,
    /// Listings examined, by category.
    pub per_category: BTreeMap<String, (u64, u64)>,
    pub current: String,
    pub error: String,
    /// Totals since the service started.
    pub total_seen: u64,
    pub total_updated: u64,
}

fn board() -> &'static Mutex<BTreeMap<&'static str, Scanner>> {
    static BOARD: OnceLock<Mutex<BTreeMap<&'static str, Scanner>>> = OnceLock::new();
    BOARD.get_or_init(Mutex::default)
}

fn with(id: &'static str, f: impl FnOnce(&mut Scanner)) {
    if let Ok(mut b) = board().lock() {
        let s = b.entry(id).or_insert_with(|| Scanner {
            id,
            ..Scanner::default()
        });
        f(s);
    }
}

/// Start of a pass.
pub fn begin(id: &'static str, available: bool) {
    let now = crate::import::text::now();
    with(id, |s| {
        s.available = available;
        s.running = available;
        s.started_at = now;
        s.seen = 0;
        s.updated = 0;
        s.per_category.clear();
        s.current.clear();
        s.error.clear();
    });
}

/// A listing is examined.
pub fn item(id: &'static str, category: &str, title: &str) {
    with(id, |s| {
        s.seen += 1;
        s.total_seen += 1;
        s.per_category.entry(category.to_owned()).or_default().0 += 1;
        s.current = title.chars().take(120).collect();
    });
}

/// The examined listing has been completed.
pub fn updated(id: &'static str, category: &str) {
    with(id, |s| {
        s.updated += 1;
        s.total_updated += 1;
        s.per_category.entry(category.to_owned()).or_default().1 += 1;
    });
}

pub fn end(id: &'static str, error: Option<String>) {
    let now = crate::import::text::now();
    with(id, |s| {
        s.running = false;
        s.finished_at = now;
        s.current.clear();
        s.error = error.unwrap_or_default();
    });
}

/// State of the sources, key presence re-read each time: a key
/// saved (or erased) shows up immediately, without waiting for the pass.
pub fn snapshot() -> Vec<Scanner> {
    let mut list: Vec<Scanner> = board()
        .lock()
        .map(|b| b.values().cloned().collect())
        .unwrap_or_default();
    for s in &mut list {
        s.available = key_present(s.id);
    }
    list
}

/// True if the source has its keys (or does not require any).
pub fn key_present(id: &str) -> bool {
    use veldra_core::keychain::Keychain;
    use veldra_core::secrets::ApiKey;
    let has = |k: ApiKey| k.get(&Keychain).ok().flatten().is_some();
    match id {
        "tmdb" => has(ApiKey::Tmdb),
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_one_pass() {
        begin("essai", true);
        item("essai", "film", "Nosferatu");
        updated("essai", "film");
        item("essai", "film", "Sintel");
        end("essai", None);
        let s = snapshot().into_iter().find(|s| s.id == "essai").unwrap();
        assert_eq!((s.seen, s.updated, s.running), (2, 1, false));
        assert_eq!(s.per_category["film"], (2, 1));
    }
}
