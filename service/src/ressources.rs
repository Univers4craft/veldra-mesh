//! Ressources du serveur (Réglages › Serveur › Ressources), pour les petits
//! NAS. Seul un relais (`VELDRA_RELAIS`) se limite ; un PC garde ses réglages
//! habituels.
//!
//! - Processeur : nombre de fils du moteur torrent (`worker_threads`).
//! - Torrents actifs : plafond du nombre de téléchargements en même temps.
//! - Connexions : réparties entre les torrents actifs (pairs par torrent).
//! - Mémoire : relevée chaque minute (VmRSS). Au-delà de la limite, plus
//!   aucun nouveau téléchargement ne démarre et un seul reste actif, jusqu'à
//!   ce que la mémoire redescende. L'image Docker limite aussi les zones de
//!   l'allocateur (`MALLOC_ARENA_MAX`), et la limite stricte se règle dans
//!   le NAS (`mem_limit` de docker compose).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use veldra_core::relais_reglages::Ressources;
use veldra_core::settings::Settings;

static OVER: AtomicBool = AtomicBool::new(false);

fn limits() -> Option<Ressources> {
    crate::relais::active().then(|| Settings::load().ressources)
}

/// Fils du moteur torrent (`None` : selon le processeur).
pub fn worker_threads(settings: &Settings) -> Option<usize> {
    if !crate::relais::active() {
        return None;
    }
    let n = usize::from(settings.ressources.coeurs);
    (n > 0).then_some(n)
}

/// Téléchargements actifs en même temps : le réglage habituel, plafonné par
/// les ressources du serveur (et ramené à 1 quand la mémoire déborde).
pub fn max_active(settings: &Settings) -> usize {
    let usual = usize::from(settings.max_active_downloads);
    if !crate::relais::active() {
        return usual;
    }
    if OVER.load(Ordering::Relaxed) {
        return 1;
    }
    usual.min(usize::from(settings.ressources.torrents).max(1))
}

/// Pairs par torrent : les connexions du serveur réparties entre ses
/// torrents actifs (entre 10 et `usual`).
pub fn peers_per_torrent(settings: &Settings, usual: usize) -> usize {
    if !crate::relais::active() {
        return usual;
    }
    let r = &settings.ressources;
    (usize::from(r.connexions) / usize::from(r.torrents.max(1))).clamp(10, usual.max(10))
}

/// Mémoire utilisée par le service, en octets (Linux).
pub fn memory_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    rss_of(&status)
}

fn rss_of(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Relevé de la mémoire, chaque minute (relais seulement).
pub fn start() {
    if !crate::relais::active() {
        return;
    }
    std::thread::Builder::new()
        .name("veldra-ressources".into())
        .spawn(|| loop {
            if let (Some(r), Some(used)) = (limits(), memory_bytes()) {
                let limit = u64::from(r.memoire_mo) * 1024 * 1024;
                // 10 % de marge avant de repartir, pour ne pas osciller.
                let over = limit > 0 && used > limit;
                let back = limit == 0 || used < limit / 10 * 9;
                let was = OVER.load(Ordering::Relaxed);
                if over && !was {
                    OVER.store(true, Ordering::Relaxed);
                    eprintln!(
                        "ressources : {} Mo utilisés pour {} Mo permis, un seul téléchargement à la fois",
                        used / 1024 / 1024,
                        r.memoire_mo
                    );
                } else if was && back {
                    OVER.store(false, Ordering::Relaxed);
                    eprintln!("ressources : mémoire revenue sous la limite");
                }
            }
            std::thread::sleep(Duration::from_secs(60));
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_de_vmrss() {
        let s = "Name:\tveldrad\nVmPeak:\t  900000 kB\nVmRSS:\t  217088 kB\nThreads:\t12\n";
        assert_eq!(rss_of(s), Some(217_088 * 1024));
        assert_eq!(rss_of("Name: x\n"), None);
    }
}
