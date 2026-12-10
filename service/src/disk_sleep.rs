//! Disk sleep of a relay (Settings › Server), for a NAS or a
//! small server whose disks should be able to spin down.
//!
//! When enabled, it splits time into "sessions" and "rests":
//! - during a session (a few minutes every N hours, and at
//!   startup), the relay does all its disk work: sampling the
//!   peers' listings, sources, enrichment, relayed mail, flushing the
//!   catalog log, updates;
//! - during rest, these jobs wait (`pause`, `pause_blocking`), incoming
//!   mail is politely refused (the sender keeps it and retries),
//!   and, if the user chose so, torrents are paused.
//!
//! The DHT, searches, the Mesh and serving listings to
//! others continue from memory. Downloading a shared
//! file necessarily wakes the disk: hence the choice "keep
//! sharing between sessions".
//!
//! Outside a relay (desktop app), disk sleep does not exist: `resting`
//! is always false.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::Notify;
use veldra_core::disk_sleep::DiskSleep;

/// Minimum duration of a session: the time for each pending job
/// to wake up and start.
const MIN_SESSION: Duration = Duration::from_secs(3 * 60);
/// A session never lasts longer: the rest will wait for the next one.
const MAX_SESSION: Duration = Duration::from_secs(30 * 60);
/// First session: the startup itself (opening the catalog, indexes...).
const STARTUP_SESSION: Duration = Duration::from_secs(5 * 60);
const POLL: Duration = Duration::from_secs(5);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static EVERY_HOURS: AtomicU8 = AtomicU8::new(3);
static SEED_BETWEEN: AtomicBool = AtomicBool::new(true);
static WORKING: AtomicBool = AtomicBool::new(true);
static NOW_ASKED: AtomicBool = AtomicBool::new(false);
static BUSY: AtomicUsize = AtomicUsize::new(0);
static NEXT_AT: AtomicU64 = AtomicU64::new(0);
static LAST_AT: AtomicU64 = AtomicU64::new(0);
static LAST_SECS: AtomicU64 = AtomicU64::new(0);
static LAST_LISTINGS: AtomicU64 = AtomicU64::new(0);

/// Wakes the pending jobs when a session starts.
struct Signal {
    generation: Mutex<u64>,
    cv: Condvar,
    notify: Notify,
}

fn signal() -> &'static Signal {
    static S: OnceLock<Signal> = OnceLock::new();
    S.get_or_init(|| Signal {
        generation: Mutex::new(0),
        cv: Condvar::new(),
        notify: Notify::new(),
    })
}

fn changed() {
    let s = signal();
    if let Ok(mut g) = s.generation.lock() {
        *g += 1;
    }
    s.cv.notify_all();
    s.notify.notify_waiters();
}

/// Reads the setting at startup (the relay restarts when it is applied).
pub fn configure(v: &DiskSleep) {
    let on = v.active && crate::relay::active();
    ACTIVE.store(on, Ordering::SeqCst);
    EVERY_HOURS.store(v.every_hours.max(1), Ordering::SeqCst);
    SEED_BETWEEN.store(v.seed_between, Ordering::SeqCst);
}

/// True during rest: nothing must write to the disk.
pub fn resting() -> bool {
    ACTIVE.load(Ordering::SeqCst) && !WORKING.load(Ordering::SeqCst)
}

/// True during rest when sharing must also stop.
pub fn seed_paused() -> bool {
    resting() && !SEED_BETWEEN.load(Ordering::SeqCst)
}

/// Requests a session right now (app button).
pub fn run_now() -> bool {
    if !ACTIVE.load(Ordering::SeqCst) {
        return false;
    }
    // Already in a session: nothing to do.
    if !WORKING.load(Ordering::SeqCst) {
        NOW_ASKED.store(true, Ordering::SeqCst);
        changed();
    }
    true
}

/// Job in progress: the session waits for it to finish (within the limit of
/// `MAX_SESSION`).
pub struct Busy(());

impl Drop for Busy {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

pub fn busy() -> Busy {
    BUSY.fetch_add(1, Ordering::SeqCst);
    Busy(())
}

/// Replaces `tokio::time::sleep(d)` in periodic jobs: waits
/// `d` (or the start of a session), then, at rest, the next session.
pub async fn pause(d: Duration) {
    let s = signal();
    tokio::select! {
        () = tokio::time::sleep(d) => {}
        () = s.notify.notified(), if resting() => {}
    }
    wait_session().await;
}

/// Waits for the end of the rest (returns immediately outside disk sleep).
pub async fn wait_session() {
    let s = signal();
    loop {
        let notified = s.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        if !resting() {
            return;
        }
        notified.await;
    }
}

/// Like `pause`, for an ordinary thread.
pub fn pause_blocking(d: Duration) {
    let s = signal();
    let Ok(g) = s.generation.lock() else {
        std::thread::sleep(d);
        return;
    };
    let start = *g;
    let Ok((g, _)) =
        s.cv.wait_timeout_while(g, d, |gen| *gen == start || resting())
    else {
        return;
    };
    drop(s.cv.wait_while(g, |_| resting()));
}

/// State shown in Settings › Server.
#[derive(Debug, Clone, Serialize)]
pub struct State {
    pub working: bool,
    pub next_at: u64,
    pub last_at: u64,
    pub last_secs: u64,
    #[serde(rename = "last_fiches")]
    pub last_listings: u64,
}

pub fn state() -> Option<State> {
    ACTIVE.load(Ordering::SeqCst).then(|| State {
        working: WORKING.load(Ordering::SeqCst),
        next_at: NEXT_AT.load(Ordering::SeqCst),
        last_at: LAST_AT.load(Ordering::SeqCst),
        last_secs: LAST_SECS.load(Ordering::SeqCst),
        last_listings: LAST_LISTINGS.load(Ordering::SeqCst),
    })
}

/// What disk sleep asks of the rest of the service.
pub struct Hooks {
    /// Number of catalog listings (for "N new listings").
    pub count: Box<dyn Fn() -> u64 + Send>,
    /// End of session: flush the catalog log to disk.
    pub flush: Box<dyn Fn() + Send>,
    pub engine: crate::torrent::Engine,
}

/// Starts the session metronome (nothing outside disk sleep).
pub fn start(hooks: Hooks) {
    if !ACTIVE.load(Ordering::SeqCst) {
        WORKING.store(false, Ordering::SeqCst);
        return;
    }
    let _ = std::thread::Builder::new()
        .name("veille-disques".into())
        .spawn(move || run(hooks));
}

fn run(hooks: Hooks) {
    let mut paused: Vec<String> = Vec::new();
    // Startup counts as a session.
    let mut started = Instant::now();
    let mut started_at = now();
    let mut before = (hooks.count)();
    let mut min = STARTUP_SESSION;
    loop {
        // End of session: minimum elapsed, jobs finished (or too long).
        while started.elapsed() < min
            || (BUSY.load(Ordering::SeqCst) > 0 && started.elapsed() < MAX_SESSION)
        {
            std::thread::sleep(POLL);
        }
        (hooks.flush)();
        if !SEED_BETWEEN.load(Ordering::SeqCst) {
            paused = hooks.engine.disk_sleep_pause();
        }
        LAST_AT.store(started_at, Ordering::SeqCst);
        LAST_SECS.store(started.elapsed().as_secs(), Ordering::SeqCst);
        LAST_LISTINGS.store((hooks.count)().saturating_sub(before), Ordering::SeqCst);
        let every = Duration::from_secs(u64::from(EVERY_HOURS.load(Ordering::SeqCst)) * 3600);
        NEXT_AT.store(now() + every.as_secs(), Ordering::SeqCst);
        WORKING.store(false, Ordering::SeqCst);
        changed();
        eprintln!(
            "disk sleep: rest until the next session (in {} h)",
            every.as_secs() / 3600
        );

        // Repos.
        let rest = Instant::now();
        while rest.elapsed() < every && !NOW_ASKED.swap(false, Ordering::SeqCst) {
            let s = signal();
            if let Ok(g) = s.generation.lock() {
                let left = every.saturating_sub(rest.elapsed());
                let _ = s.cv.wait_timeout(g, left.min(Duration::from_secs(60)));
            }
        }

        // Session.
        started = Instant::now();
        started_at = now();
        before = (hooks.count)();
        min = MIN_SESSION;
        WORKING.store(true, Ordering::SeqCst);
        changed();
        hooks.engine.disk_sleep_resume(&paused);
        paused.clear();
        eprintln!("disk sleep: work session");
    }
}

fn now() -> u64 {
    crate::import::text::now()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outside_relay_never_at_rest() {
        // Without VELDRA_RELAIS, the setting is ignored.
        configure(&DiskSleep {
            active: true,
            ..DiskSleep::default()
        });
        WORKING.store(false, Ordering::SeqCst);
        assert!(!resting());
        assert!(!run_now());
        assert!(state().is_none());
    }

    #[test]
    fn busy_count() {
        let before = BUSY.load(Ordering::SeqCst);
        {
            let _b = busy();
            assert_eq!(BUSY.load(Ordering::SeqCst), before + 1);
        }
        assert_eq!(BUSY.load(Ordering::SeqCst), before);
    }
}
