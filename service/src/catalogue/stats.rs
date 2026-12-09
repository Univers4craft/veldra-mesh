//! Chiffres du catalogue pour l'onglet « Scan » : par catégorie, combien de
//! fiches ont une affiche, un résumé, et combien attendent encore d'être
//! cherchées par une source d'infos.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

use super::{meta::TRIED_PREFIX, Catalogue};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CategoryStats {
    pub category: String,
    pub total: u64,
    pub with_image: u64,
    pub with_description: u64,
    /// Jamais cherchées par aucune source.
    pub waiting: u64,
}

impl Catalogue {
    /// Lit `fiche_search` pour le résumé : relire la fiche entière (image
    /// comprise) prenait plus d'une seconde sur un gros catalogue.
    pub fn scan_stats(&self) -> rusqlite::Result<Vec<CategoryStats>> {
        let mut stmt = self.db.prepare(
            "SELECT category, COUNT(*),
                    SUM(has_image),
                    SUM(EXISTS(SELECT 1 FROM fiche_search s WHERE s.id = fiches.id AND s.has_desc)),
                    SUM(source NOT IN (SELECT source FROM enrich_tried)
                        AND ?1 || source NOT IN (SELECT source FROM enrich_tried))
             FROM fiches GROUP BY category ORDER BY COUNT(*) DESC",
        )?;
        let rows = stmt.query_map([TRIED_PREFIX], |r| {
            Ok(CategoryStats {
                category: r.get(0)?,
                total: r.get::<_, i64>(1)? as u64,
                with_image: r.get::<_, Option<i64>>(2)?.unwrap_or(0) as u64,
                with_description: r.get::<_, Option<i64>>(3)?.unwrap_or(0) as u64,
                waiting: r.get::<_, Option<i64>>(4)?.unwrap_or(0) as u64,
            })
        })?;
        rows.collect()
    }
}

/// Durée pendant laquelle les chiffres de l'onglet « Scan » sont resservis
/// tels quels.
pub const STATS_KEEP: Duration = Duration::from_secs(30);

/// Chiffres de l'onglet « Scan », calculés une seule fois à la fois et
/// gardés `STATS_KEEP`. Le calcul parcourt toute la base (une seconde ou
/// plus sur un gros catalogue) et Réglages › Sources le redemande toutes
/// les 5 s : sans cela, les calculs s'empilaient jusqu'à prendre toutes les
/// connexions de lecture et l'ouverture d'une fiche répondait « occupé ».
pub struct StatsMemo {
    last: Mutex<Option<(Instant, Vec<CategoryStats>)>>,
    computing: Mutex<()>,
}

impl StatsMemo {
    pub const fn new() -> Self {
        Self {
            last: Mutex::new(None),
            computing: Mutex::new(()),
        }
    }

    fn kept(&self, fresh_only: bool) -> Option<Vec<CategoryStats>> {
        let last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        last.as_ref()
            .filter(|(at, _)| !fresh_only || at.elapsed() < STATS_KEEP)
            .map(|(_, v)| v.clone())
    }

    /// Chiffres récents, sinon `compute` ; si un calcul est déjà en cours,
    /// les derniers chiffres connus (vides la toute première fois) plutôt
    /// qu'un deuxième parcours de la base.
    pub fn get(
        &self,
        compute: impl FnOnce() -> rusqlite::Result<Vec<CategoryStats>>,
    ) -> rusqlite::Result<Vec<CategoryStats>> {
        if let Some(v) = self.kept(true) {
            return Ok(v);
        }
        let Ok(_computing) = self.computing.try_lock() else {
            return Ok(self.kept(false).unwrap_or_default());
        };
        // Calculés pendant qu'on attendait le verrou.
        if let Some(v) = self.kept(true) {
            return Ok(v);
        }
        match compute() {
            Ok(v) => {
                *self.last.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((Instant::now(), v.clone()));
                Ok(v)
            }
            // Calcul coupé (base très occupée) : les derniers chiffres valent mieux qu'une erreur.
            Err(e) => self.kept(false).ok_or(e),
        }
    }
}

impl Default for StatsMemo {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn count_by_category() {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let stats = c.scan_stats().unwrap();
        assert!(!stats.is_empty());
        assert!(stats
            .iter()
            .all(|s| s.with_image <= s.total && s.waiting <= s.total));
    }

    #[test]
    fn single_computation_at_a_time_and_kept() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        let memo = Arc::new(StatsMemo::new());
        let calls = Arc::new(AtomicUsize::new(0));
        let one = || CategoryStats {
            category: "film".into(),
            total: 1,
            with_image: 0,
            with_description: 0,
            waiting: 0,
        };
        // Un calcul long en cours : les autres demandes n'en lancent pas un
        // deuxième et repartent tout de suite.
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
        let slow = {
            let (memo, calls) = (memo.clone(), calls.clone());
            std::thread::spawn(move || {
                memo.get(|| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    started_tx.send(()).unwrap();
                    go_rx.recv().unwrap();
                    Ok(vec![one()])
                })
                .unwrap()
            })
        };
        started_rx.recv().unwrap();
        for _ in 0..10 {
            let got = memo
                .get(|| {
                    calls.fetch_add(1, Ordering::SeqCst);
                    Ok(vec![])
                })
                .unwrap();
            assert!(got.is_empty());
        }
        go_tx.send(()).unwrap();
        assert_eq!(slow.join().unwrap(), vec![one()]);
        // Ensuite, resservis sans recalcul.
        let got = memo.get(|| unreachable!("gardés")).unwrap();
        assert_eq!(got, vec![one()]);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn cut_computation_returns_the_last_figures() {
        let memo = StatsMemo::new();
        let err = || rusqlite::Error::InvalidQuery;
        assert!(memo.get(|| Err(err())).is_err());
        memo.get(|| Ok(vec![])).unwrap();
        *memo.last.lock().unwrap() = Some((Instant::now() - STATS_KEEP * 2, vec![]));
        assert_eq!(memo.get(|| Err(err())).unwrap(), vec![]);
    }
}
