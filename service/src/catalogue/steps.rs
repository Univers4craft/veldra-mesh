//! Progress of a catalogue search, step by step: during
//! "Load more", the interface shows what the service is doing
//! (see `Catalogue::search`). The interface gives a tracking number
//! with its search, then reads `GET /v1/catalogue/etape/<number>` (fast
//! API queue: answers even when the long reads are busy).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Steps of `Catalogue::search`, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Counters per category: the first read, which discards dead
    /// torrents and duplicates.
    Filters = 0,
    /// Counters per genre and total number of listings.
    Counters = 1,
    /// Dubious sharers put after all the others.
    Sharers = 2,
    /// Reading the listings of the page.
    Page = 3,
}

/// Number of steps on the service side (the interface adds the posters).
pub const STEPS: usize = 4;
/// Trackers kept at most (one search at a time in practice).
const MAX_TRACKED: usize = 32;
/// A finished tracker stays readable for a while, then it is forgotten.
const KEEP: Duration = Duration::from_secs(60);

struct Tracked {
    step: Step,
    debut: Instant,
    durations_ms: Vec<u64>,
    finished: Option<Instant>,
}

static TRACKED: Mutex<Option<HashMap<String, Tracked>>> = Mutex::new(None);

/// Background tidying of the catalogue (see `Catalogue::tidy_plan`):
/// copies checked and copies to check. The interface shows it during
/// a slow search, which it is often the cause of.
static CLEANUP_DONE: AtomicUsize = AtomicUsize::new(0);
static MENAGE_TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Start of the tidying: `total` copies to check.
pub fn menage_debut(total: usize) {
    CLEANUP_DONE.store(0, Ordering::Relaxed);
    MENAGE_TOTAL.store(total, Ordering::Relaxed);
}

/// `n` more copies checked.
pub fn cleanup_progress(n: usize) {
    CLEANUP_DONE.fetch_add(n, Ordering::Relaxed);
}

/// End of the tidying (finished or stopped).
pub fn menage_fin() {
    MENAGE_TOTAL.store(0, Ordering::Relaxed);
}

/// Tidying in progress: (copies checked, copies to check).
pub fn menage() -> Option<(usize, usize)> {
    let total = MENAGE_TOTAL.load(Ordering::Relaxed);
    let done = CLEANUP_DONE.load(Ordering::Relaxed).min(total);
    (total > 0 && done < total).then_some((done, total))
}

/// What the interface reads.
#[derive(Debug, Serialize, PartialEq)]
pub struct Progress {
    /// Current step (0 to 3), or 4 when the search is finished.
    #[serde(rename = "etape")]
    pub step: usize,
    /// Duration of each finished step, in milliseconds.
    #[serde(rename = "durees_ms")]
    pub durations_ms: Vec<u64>,
    #[serde(rename = "fini")]
    pub finished: bool,
}

/// Accepted tracking number: short, letters and digits only.
pub fn valid(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Tracking of a search: each `passe` finishes the current step. Without a
/// number (or an invalid number), nothing is recorded.
pub struct StepTracker(Option<String>);

impl StepTracker {
    pub fn new(id: Option<&str>) -> Self {
        let id = id.filter(|id| valid(id)).map(str::to_owned);
        if let Some(id) = &id {
            let mut guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            map.retain(|_, s| s.finished.is_none_or(|at| at.elapsed() < KEEP));
            if map.len() >= MAX_TRACKED {
                // The oldest gives up its place.
                if let Some(old) = map
                    .iter()
                    .min_by_key(|(_, s)| s.debut)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&old);
                }
            }
            let now = Instant::now();
            map.insert(
                id.clone(),
                Tracked {
                    step: Step::Filters,
                    debut: now,
                    durations_ms: Vec::new(),
                    finished: None,
                },
            );
        }
        Self(id)
    }

    /// The current step is finished, `suivante` begins.
    pub fn passed(&self, next: Step) {
        self.with(|s| {
            while s.durations_ms.len() < next as usize {
                s.durations_ms.push(ms(s.debut.elapsed()));
                s.debut = Instant::now();
            }
            s.step = next;
        });
    }

    fn with(&self, f: impl FnOnce(&mut Tracked)) {
        let Some(id) = &self.0 else { return };
        let mut guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_mut().and_then(|m| m.get_mut(id)) {
            f(s);
        }
    }
}

impl Drop for StepTracker {
    /// Search finished (or in error): the last step is closed.
    fn drop(&mut self) {
        self.with(|s| {
            if s.finished.is_none() {
                s.durations_ms.push(ms(s.debut.elapsed()));
                s.finished = Some(Instant::now());
            }
        });
    }
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Progress of a tracker, `None` if it is unknown (not yet arrived, or forgotten).
pub fn lire(id: &str) -> Option<Progress> {
    let guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard.as_ref()?.get(id)?;
    let finished = s.finished.is_some();
    Some(Progress {
        step: if finished { STEPS } else { s.step as usize },
        durations_ms: s.durations_ms.clone(),
        finished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_in_order() {
        let step_tracker = StepTracker::new(Some("essai1"));
        assert_eq!(lire("essai1").unwrap().step, 0);
        step_tracker.passed(Step::Counters);
        step_tracker.passed(Step::Page); // Sharers skipped (none dubious)
        let a = lire("essai1").unwrap();
        assert_eq!(a.step, 3);
        assert_eq!(a.durations_ms.len(), 3);
        assert!(!a.finished);
        drop(step_tracker);
        let a = lire("essai1").unwrap();
        assert!(a.finished);
        assert_eq!(a.step, STEPS);
        assert_eq!(a.durations_ms.len(), STEPS);
    }

    #[test]
    fn without_number_nothing_is_rated() {
        let step_tracker = StepTracker::new(Some("../pas bon"));
        step_tracker.passed(Step::Page);
        assert!(lire("../pas bon").is_none());
        assert!(!valid(""));
        assert!(!valid(&"a".repeat(33)));
        assert!(valid("abc123"));
    }
}
