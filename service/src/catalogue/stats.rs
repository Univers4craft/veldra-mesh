//! Catalogue figures for the "Scan" tab: per category, how many
//! listings have a poster, a summary, and how many are still waiting to be
//! searched by an info source.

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
    /// Never searched by any source.
    pub waiting: u64,
}

impl Catalogue {
    /// Reads `fiche_search` for the summary: re-reading the whole listing (image
    /// included) took more than a second on a large catalogue.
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

/// Time during which the figures of the "Scan" tab are served again
/// as is.
pub const STATS_KEEP: Duration = Duration::from_secs(30);

/// Figures of the "Scan" tab, computed once at a time and
/// kept `STATS_KEEP`. The computation goes through the whole database (a second or
/// more on a large catalogue) and Settings › Sources asks for it again every
/// 5 s: without that, computations piled up until they took all the
/// read connections and opening a listing answered "busy".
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

    /// Recent figures, otherwise `compute`; if a computation is already running,
    /// the last known figures (empty the very first time) rather
    /// than a second pass over the database.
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
        // Computed while we were waiting for the lock.
        if let Some(v) = self.kept(true) {
            return Ok(v);
        }
        match compute() {
            Ok(v) => {
                *self.last.lock().unwrap_or_else(|e| e.into_inner()) =
                    Some((Instant::now(), v.clone()));
                Ok(v)
            }
            // Computation cut (very busy database): the last figures are better than an error.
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
        // A long computation in progress: the other requests do not start
        // a second one and leave right away.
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
        // Then, served again without recomputation.
        let got = memo.get(|| unreachable!("kept")).unwrap();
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
