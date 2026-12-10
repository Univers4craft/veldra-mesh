//! Server resources (Settings › Server › Resources), for small
//! NAS devices. Only a relay (`VELDRA_RELAIS`) limits itself; a PC keeps its usual
//! settings.
//!
//! - CPU: number of torrent engine threads (`worker_threads`).
//! - Active torrents: cap on the number of simultaneous downloads.
//! - Connections: spread across the active torrents (peers per torrent).
//! - Memory: sampled every minute (VmRSS). Above the limit, no new
//!   download starts and only one stays active, until the memory
//!   drops back. The Docker image also limits the allocator arenas
//!   (`MALLOC_ARENA_MAX`), and the hard limit is set in the NAS
//!   (`mem_limit` in docker compose).

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use veldra_core::relay_settings::Resources;
use veldra_core::settings::Settings;

static OVER: AtomicBool = AtomicBool::new(false);

fn limits() -> Option<Resources> {
    crate::relay::active().then(|| Settings::load().resources)
}

/// Torrent engine threads (`None`: depends on the CPU).
pub fn worker_threads(settings: &Settings) -> Option<usize> {
    if !crate::relay::active() {
        return None;
    }
    let n = usize::from(settings.resources.cores);
    (n > 0).then_some(n)
}

/// Simultaneous active downloads: the usual setting, capped by the
/// server resources (and brought down to 1 when memory overflows).
pub fn max_active(settings: &Settings) -> usize {
    let usual = usize::from(settings.max_active_downloads);
    if !crate::relay::active() {
        return usual;
    }
    if OVER.load(Ordering::Relaxed) {
        return 1;
    }
    usual.min(usize::from(settings.resources.torrents).max(1))
}

/// Peers per torrent: the server's connections spread across its
/// active torrents (between 10 and `usual`).
pub fn peers_per_torrent(settings: &Settings, usual: usize) -> usize {
    if !crate::relay::active() {
        return usual;
    }
    let r = &settings.resources;
    (usize::from(r.connexions) / usize::from(r.torrents.max(1))).clamp(10, usual.max(10))
}

/// Memory used by the service, in bytes (Linux).
pub fn memory_bytes() -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    rss_of(&status)
}

fn rss_of(status: &str) -> Option<u64> {
    let line = status.lines().find(|l| l.starts_with("VmRSS:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

/// Memory sampling, every minute (relay only).
pub fn start() {
    if !crate::relay::active() {
        return;
    }
    std::thread::Builder::new()
        .name("veldra-ressources".into())
        .spawn(|| loop {
            if let (Some(r), Some(used)) = (limits(), memory_bytes()) {
                let limit = u64::from(r.memory_mb) * 1024 * 1024;
                // 10% margin before resuming, to avoid oscillating.
                let over = limit > 0 && used > limit;
                let back = limit == 0 || used < limit / 10 * 9;
                let was = OVER.load(Ordering::Relaxed);
                if over && !was {
                    OVER.store(true, Ordering::Relaxed);
                    eprintln!(
                        "resources: {} MB used out of {} MB allowed, only one download at a time",
                        used / 1024 / 1024,
                        r.memory_mb
                    );
                } else if was && back {
                    OVER.store(false, Ordering::Relaxed);
                    eprintln!("resources: memory back under the limit");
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
