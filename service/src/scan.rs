//! Tableau des analyses du catalogue (onglet « Scan ») : pour chaque
//! source d'infos, si elle tourne, ce qu'elle a vu et complété pendant le
//! passage en cours ou le dernier. Ces chiffres restent en mémoire.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

use serde::Serialize;

#[derive(Clone, Default, Serialize)]
pub struct Scanner {
    pub id: &'static str,
    pub running: bool,
    /// La source peut travailler (clé présente quand elle en demande une).
    pub available: bool,
    pub started_at: u64,
    pub finished_at: u64,
    /// Fiches examinées pendant ce passage.
    pub seen: u64,
    /// Fiches complétées (affiche, résumé, infos) pendant ce passage.
    pub updated: u64,
    /// Fiches examinées, par catégorie.
    pub per_category: BTreeMap<String, (u64, u64)>,
    pub current: String,
    pub error: String,
    /// Totaux depuis le démarrage du service.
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

/// Début d'un passage.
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

/// Une fiche est examinée.
pub fn item(id: &'static str, category: &str, title: &str) {
    with(id, |s| {
        s.seen += 1;
        s.total_seen += 1;
        s.per_category.entry(category.to_owned()).or_default().0 += 1;
        s.current = title.chars().take(120).collect();
    });
}

/// La fiche examinée a été complétée.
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

/// État des sources, la présence des clés relue à chaque fois : une clé
/// enregistrée (ou effacée) se voit tout de suite, sans attendre le passage.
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

/// Vrai si la source a ses clés (ou n'en demande pas).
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
