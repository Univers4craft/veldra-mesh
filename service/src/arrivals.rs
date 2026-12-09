//! Nouvelles fiches arrivées au catalogue (import, autres Veldra, partages) :
//! TMDB et les autres sources d'infos se relancent d'eux-mêmes pour les
//! compléter, au lieu d'attendre leur prochain passage horaire. Les fiches
//! arrivent par paquets : la source attend `SETTLE` que le paquet se termine
//! avant de repartir.

use std::sync::LazyLock;
use std::time::Duration;

use tokio::sync::Notify;

/// Pause avant de traiter des fiches arrivées, pour en prendre un paquet.
pub const SETTLE: Duration = Duration::from_secs(30);

pub static TMDB: LazyLock<Notify> = LazyLock::new(Notify::new);
pub static META: LazyLock<Notify> = LazyLock::new(Notify::new);

/// À appeler dès qu'une fiche nouvelle est entrée au catalogue.
pub fn new_listing() {
    TMDB.notify_one();
    META.notify_one();
}

/// Attend la prochaine raison de repartir : une demande directe (`wake`,
/// tout de suite), de nouvelles fiches (après `SETTLE`), ou le délai `next`.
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
        // Arrivée pendant un passage : gardée pour le prochain tour.
        arrivals.notify_one();
        let start = tokio::time::Instant::now();
        wait(Duration::from_secs(3600), &wake, &arrivals).await;
        assert_eq!(start.elapsed(), SETTLE);
        // Demande directe : tout de suite.
        wake.notify_one();
        let start = tokio::time::Instant::now();
        wait(Duration::from_secs(3600), &wake, &arrivals).await;
        assert!(start.elapsed() < Duration::from_secs(1));
    }
}
