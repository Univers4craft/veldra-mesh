//! Download supervisor, every few seconds:
//!
//! - **disk space**: each download must be able to finish while
//!   leaving the chosen reserve free; otherwise it is put on hold
//!   ("disque") and resumes by itself when space comes back, instead of
//!   failing on a full disk;
//! - **queue**: at most N downloads at the same time
//!   (Settings > Downloads). A stuck download (no verified data
//!   for a long time) does not take a place in the queue, so as not to
//!   block those that could progress;
//! - **retry after error**: new attempts further and further apart, the
//!   engine then rechecking the partial files;
//! - **web sources**: a download that is not progressing and whose
//!   .torrent gives web addresses (Archive.org) is completed over HTTP
//!   (see `webseed`);
//! - **tracking**: peers and verified data, for `diagnose`.
//!
//! A pause requested by the user is never lifted here.

use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use librqbit::{ManagedTorrent, TorrentStatsState};
use veldra_core::settings::Settings;

use super::diagnose::{self, STALL};
use super::watch::{Hold, Retry, Track, Watch};
use super::webseed::{Layout, WEB_AFTER, WEB_SLOW_BPS};
use super::{disk, Engine};

const TICK: Duration = Duration::from_secs(5);
/// Delays between two attempts after an error.
const BACKOFF: [Duration; 5] = [
    Duration::from_secs(30),
    Duration::from_secs(2 * 60),
    Duration::from_secs(10 * 60),
    Duration::from_secs(30 * 60),
    Duration::from_secs(60 * 60),
];
const GB: u64 = 1024 * 1024 * 1024;

pub fn start(engine: Engine, settings: Arc<RwLock<Settings>>) {
    let _ = thread::Builder::new()
        .name("superviseur".into())
        .spawn(move || loop {
            // Disk sleep, share paused: nothing is restarted.
            if crate::disk_sleep::seed_paused() {
                thread::sleep(TICK);
                continue;
            }
            let limits = settings.read().map(|s| Limits::from(&*s)).ok();
            if let Some(limits) = limits {
                tick(&engine, &limits, Instant::now());
            }
            engine.seed_tick();
            thread::sleep(TICK);
        });
}

#[derive(Debug, Clone)]
pub struct Limits {
    pub max_active: usize,
    pub reserve_bytes: u64,
    /// `None`: free space unknown, nothing is blocked.
    pub free_bytes: Option<u64>,
    /// Maximum download rate (bytes/s), 0 = unlimited.
    pub download_bps: u64,
    /// Web sources allowed (false when the VPN is down).
    pub web: bool,
}

impl From<&Settings> for Limits {
    fn from(s: &Settings) -> Self {
        Self {
            max_active: crate::resources::max_active(s),
            reserve_bytes: u64::from(s.disk_reserve_gb) * GB,
            free_bytes: disk::available(&s.download_dir),
            download_bps: u64::from(s.download_limit_kib) * 1024,
            web: !crate::vpn::is_cut(),
        }
    }
}

/// What the supervisor decides for a download.
#[derive(Debug, PartialEq, Eq)]
enum Action {
    Nothing,
    Hold,
    Start,
    /// Complete from the web sources.
    Web(Box<Layout>),
}

pub(super) fn tick(engine: &Engine, limits: &Limits, now: Instant) {
    let downloads = engine.downloads();
    let watch = engine.watch_state();
    let actions: Vec<(Action, Arc<ManagedTorrent>)> = {
        let mut w = watch.lock().unwrap_or_else(|e| e.into_inner());
        let present: Vec<&str> = downloads.iter().map(|(h, _)| h.as_str()).collect();
        let gone: Vec<String> = w
            .holds
            .keys()
            .chain(w.tracks.keys())
            .filter(|h| !present.contains(&h.as_str()))
            .cloned()
            .collect();
        for hash in gone {
            w.forget(&hash);
        }
        let mut plan = Plan::new(limits);
        downloads
            .into_iter()
            .map(|(hash, h)| (plan.decide(&mut w, &hash, &h, now), h))
            .collect()
    };
    for (action, h) in actions {
        match action {
            Action::Hold => engine.hold(&h),
            Action::Start => engine.restart(&h),
            Action::Web(layout) => engine.start_web(h, *layout, limits.download_bps),
            Action::Nothing => {}
        }
    }
}

struct Plan {
    /// Space still available to finish the downloads.
    budget: Option<u64>,
    slots: usize,
    web: bool,
}

impl Plan {
    fn new(l: &Limits) -> Self {
        Self {
            budget: l.free_bytes.map(|f| f.saturating_sub(l.reserve_bytes)),
            slots: l.max_active.max(1),
            web: l.web,
        }
    }

    fn decide(&mut self, w: &mut Watch, hash: &str, h: &ManagedTorrent, now: Instant) -> Action {
        let s = h.stats();
        follow(w, hash, &s, now);
        // Web download in progress: it occupies a place in the queue.
        if w.web.contains_key(hash) {
            self.slots = self.slots.saturating_sub(1);
            return Action::Nothing;
        }
        if s.finished {
            w.web_stale.remove(hash);
            w.release(hash);
            w.retries.remove(hash);
            return Action::Nothing;
        }
        let paused = matches!(
            s.state,
            TorrentStatsState::Paused | TorrentStatsState::Initializing { paused: true }
        );
        let held = w.holds.get(hash).copied();
        if paused && held.is_none() && s.error.is_none() {
            return Action::Nothing; // pause requested by the user
        }
        let running = !paused && s.error.is_none();

        // Disk space: what remains to be received must fit.
        let remaining = s.total_bytes.saturating_sub(s.progress_bytes);
        if let Some(budget) = self.budget.as_mut() {
            if remaining > *budget {
                w.missing.insert(hash.to_owned(), remaining - *budget);
                w.hold(hash, Hold::Disk);
                return if running {
                    Action::Hold
                } else {
                    Action::Nothing
                };
            }
            *budget -= remaining;
        }

        // Queue.
        let stalled = w.tracks.get(hash).is_some_and(|t| {
            now.duration_since(t.since) >= STALL
                && now.duration_since(t.verified_at.unwrap_or(t.since)) >= STALL
        });
        if !stalled && !w.forced.contains(hash) {
            if self.slots == 0 {
                w.hold(hash, Hold::File);
                return if running {
                    Action::Hold
                } else {
                    Action::Nothing
                };
            }
            self.slots -= 1;
        }
        let was_held = w.release(hash).is_some();

        if let Some(error) = &s.error {
            let code = diagnose::classify_error(error);
            // Full disk: the space has just been checked, we restart.
            if code != "espace_disque" && !diagnose::retryable(code) {
                return Action::Nothing;
            }
            return retry(w, hash, now);
        }
        if was_held && paused {
            return Action::Start;
        }
        if running && self.web {
            if let Some(layout) = web_wanted(w, hash, h, now) {
                return Action::Web(Box::new(layout));
            }
        }
        Action::Nothing
    }
}

/// Web sources to use: the torrent has some, and the peers send nothing
/// (or almost nothing) for a minute.
fn web_wanted(w: &mut Watch, hash: &str, h: &ManagedTorrent, now: Instant) -> Option<Layout> {
    if w.no_web.contains(hash) || w.web_retry.get(hash).is_some_and(|t| now < *t) {
        return None;
    }
    let t = w.tracks.get(hash)?;
    let live = now.duration_since(t.since);
    if live < WEB_AFTER {
        return None;
    }
    let quiet = now.duration_since(t.verified_at.unwrap_or(t.since)) >= WEB_AFTER;
    let slow = t.checked / live.as_secs().max(1) < WEB_SLOW_BPS;
    if !quiet && !slow {
        return None;
    }
    let layout = Engine::web_layout(h);
    if layout.is_none() && h.with_metadata(|_| ()).is_ok() {
        w.no_web.insert(hash.to_owned());
    }
    layout
}

/// New attempt if the delay has passed.
fn retry(w: &mut Watch, hash: &str, now: Instant) -> Action {
    match w.retries.get(hash).copied() {
        Some(r) if now < r.next_at => Action::Nothing,
        previous => {
            let attempts = previous.map_or(0, |r| r.attempts) + 1;
            let wait = BACKOFF[(attempts as usize - 1).min(BACKOFF.len() - 1)];
            w.retries.insert(
                hash.to_owned(),
                Retry {
                    attempts,
                    next_at: now + wait,
                },
            );
            // The very first attempt waits too: a transient error
            // (network, disk unmounted for a moment) has time to pass.
            if previous.is_none() {
                Action::Nothing
            } else {
                Action::Start
            }
        }
    }
}

/// Updates the tracking of peers and verified data.
fn follow(w: &mut Watch, hash: &str, s: &librqbit::TorrentStats, now: Instant) {
    let Some(live) = s.live.as_ref() else {
        w.tracks.remove(hash);
        return;
    };
    let checked = live.snapshot.downloaded_and_checked_bytes;
    let track = w
        .tracks
        .entry(hash.to_owned())
        .or_insert_with(|| Track::new(now));
    let fresh = checked > track.checked;
    track.checked = checked;
    if fresh {
        track.verified_at = Some(now);
        w.retries.remove(hash);
    }
}
