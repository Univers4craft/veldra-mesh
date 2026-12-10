//! Pace of each info source: a minimum gap between two requests
//! (their published limit) and a circuit breaker. A source that refuses or does not
//! answer three times in a row is set aside for two minutes, so as not to
//! slow down the whole catalogue nor insist on it.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Consecutive failures after which the source is set aside.
const TRIP_AFTER: u32 = 3;
/// Duration of the time set aside.
const COOL_DOWN: Duration = Duration::from_secs(120);

pub struct Pace {
    gap: Duration,
    next: Mutex<Option<Instant>>,
    failures: AtomicU32,
    tripped: Mutex<Option<Instant>>,
}

impl Pace {
    pub const fn new(gap_ms: u64) -> Self {
        Self {
            gap: Duration::from_millis(gap_ms),
            next: Mutex::new(None),
            failures: AtomicU32::new(0),
            tripped: Mutex::new(None),
        }
    }

    /// False when the source has failed too much in the last two minutes.
    pub fn open(&self) -> bool {
        if self.failures.load(Ordering::Relaxed) < TRIP_AFTER {
            return true;
        }
        let Ok(mut tripped) = self.tripped.lock() else {
            return false;
        };
        let since = *tripped.get_or_insert_with(Instant::now);
        if since.elapsed() >= COOL_DOWN {
            *tripped = None;
            self.failures.store(0, Ordering::Relaxed);
            return true;
        }
        false
    }

    /// Reserves the next slot then waits for it: several searches in
    /// parallel line up one behind the other.
    pub async fn wait(&self) {
        let slot = {
            let Ok(mut next) = self.next.lock() else {
                return;
            };
            let now = Instant::now();
            let slot = next.map_or(now, |n| n.max(now));
            *next = Some(slot + self.gap);
            slot
        };
        tokio::time::sleep_until(slot.into()).await;
    }

    /// Records the result of a request and returns it unchanged.
    pub fn record<T>(&self, result: anyhow::Result<T>) -> anyhow::Result<T> {
        match &result {
            Ok(_) => self.failures.store(0, Ordering::Relaxed),
            Err(_) => {
                self.failures.fetch_add(1, Ordering::Relaxed);
            }
        }
        result
    }

    /// New pass: the source gets its chance again.
    pub fn reset(&self) {
        self.failures.store(0, Ordering::Relaxed);
        if let Ok(mut tripped) = self.tripped.lock() {
            *tripped = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cuts_off_after_three_failures() {
        let p = Pace::new(0);
        for _ in 0..3 {
            assert!(p.open());
            let _ = p.record::<()>(Err(anyhow::anyhow!("429")));
        }
        assert!(!p.open());
        p.reset();
        assert!(p.open());
        let _ = p.record(Ok(()));
        assert!(p.open());
    }
}
