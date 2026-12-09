//! Rythme de chaque source d'infos : un écart minimal entre deux requêtes
//! (leur limite publiée) et un coupe-circuit. Une source qui refuse ou ne
//! répond pas trois fois de suite est laissée de côté deux minutes, pour ne
//! pas ralentir tout le catalogue ni insister auprès d'elle.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Échecs de suite après lesquels la source est mise de côté.
const TRIP_AFTER: u32 = 3;
/// Durée de la mise de côté.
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

    /// Faux quand la source a trop échoué ces deux dernières minutes.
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

    /// Réserve le prochain créneau puis l'attend : plusieurs recherches en
    /// parallèle se rangent l'une derrière l'autre.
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

    /// Note le résultat d'une requête et le rend tel quel.
    pub fn record<T>(&self, result: anyhow::Result<T>) -> anyhow::Result<T> {
        match &result {
            Ok(_) => self.failures.store(0, Ordering::Relaxed),
            Err(_) => {
                self.failures.fetch_add(1, Ordering::Relaxed);
            }
        }
        result
    }

    /// Nouveau passage : la source a de nouveau sa chance.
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
