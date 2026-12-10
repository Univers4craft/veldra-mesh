//! New listings that arrived in the catalogue (import, other Veldra nodes, shares):
//! TMDB and the other info sources rerun on their own to complete them,
//! instead of waiting for their next hourly pass. Listings arrive in
//! batches: the source waits `SETTLE` for the batch to finish before
//! starting again.

use std::sync::LazyLock;
use std::time::Duration;

use tokio::sync::Notify;

/// Pause before processing arrived listings, to pick up a whole batch.
pub const SETTLE: Duration = Duration::from_secs(30);

pub static TMDB: LazyLock<Notify> = LazyLock::new(Notify::new);
pub static META: LazyLock<Notify> = LazyLock::new(Notify::new);

/// To be called as soon as a new listing has entered the catalogue.
pub fn new_listing() {
    TMDB.notify_one();
    META.notify_one();
}

/// Waits for the next reason to start again: a direct request (`wake`,
/// immediately), new listings (after `SETTLE`), or the `next` delay.
pub async fn wait(next: Duration, wake: &Notify, arrivals: &Notify) {
    tokio::select! {
        _ = wake.notified() => {}
        _ = arrivals.notified() => tokio::time::sleep(SETTLE).await,
        _ = tokio::time::sleep(next) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn arrival_then_short_wait() {
        let wake = Notify::new();
        let arrivals = Notify::new();
        // Arrived during a pass: kept for the next round.
        arrivals.notify_one();
        let start = tokio::time::Instant::now();
        wait(Duration::from_secs(3600), &wake, &arrivals).await;
        assert_eq!(start.elapsed(), SETTLE);
        // Direct request: immediately.
        wake.notify_one();
        let start = tokio::time::Instant::now();
        wait(Duration::from_secs(3600), &wake, &arrivals).await;
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
