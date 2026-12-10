//! Full rescan of the database, started from Settings › Catalogue sources.
//!
//! The work itself is done by the usual TMDB passes
//! (`enrich`) and those of the other sources (`meta`), in the background: the rescan
//! clears the attempts of incomplete listings (see `catalogue::rescan`), which
//! then come after the new listings. No request from
//! the interface waits for the write lock: starting and cancelling
//! happen in a separate task, progress is read on a read
//! connection.
//!
//! The rescan is over when all its listings have been reprocessed, or when a
//! complete TMDB pass followed by one of the other sources has finished since
//! it started (the remaining listings could not be searched: unreachable
//! source, listing gone...).

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use serde_json::json;
use tiny_http::{Method, Request};

use crate::api::{Reply, Services};
use crate::catalogue::{Catalogue, RescanProgress};
use crate::import::text::now;

/// Key of this PC, to sort its "Other" listings (given by `meta`).
static MINE: OnceLock<String> = OnceLock::new();
/// Start in progress (listing list not yet written).
static PREPARING: AtomicBool = AtomicBool::new(false);
/// Last successful TMDB pass (start, end) and of the other sources (start).
static TMDB_BEGAN: AtomicU64 = AtomicU64::new(0);
static TMDB_ENDED: AtomicU64 = AtomicU64::new(0);
static META_BEGAN: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
pub enum Pass {
    Tmdb,
    Meta,
}

pub fn set_mine(publisher_hex: String) {
    let _ = MINE.set(publisher_hex);
}

/// To be called at the end of each pass of TMDB or of the other sources.
pub fn pass_done(catalogue: &Mutex<Catalogue>, pass: Pass, began: u64, ok: bool) {
    if ok {
        match pass {
            Pass::Tmdb => {
                TMDB_BEGAN.store(began, Ordering::Relaxed);
                TMDB_ENDED.store(now(), Ordering::Relaxed);
            }
            Pass::Meta => META_BEGAN.store(began, Ordering::Relaxed),
        }
    }
    let Ok(cat) = catalogue.lock() else {
        return;
    };
    let Ok(Some(p)) = cat.rescan_progress() else {
        return;
    };
    if p.active() && is_over(&p) {
        if let Err(e) = cat.rescan_finish(now()) {
            eprintln!("rescan: {e}");
        }
    }
}

fn is_over(p: &RescanProgress) -> bool {
    let (tmdb_began, tmdb_ended, meta_began) = (
        TMDB_BEGAN.load(Ordering::Relaxed),
        TMDB_ENDED.load(Ordering::Relaxed),
        META_BEGAN.load(Ordering::Relaxed),
    );
    p.done >= p.total || (tmdb_began >= p.started_at && meta_began >= tmdb_ended)
}

/// Routes `/v1/catalogue/rescan`; `None` for the other addresses.
pub fn route(s: &Services, request: &Request) -> Option<Reply> {
    let url = request.url();
    let path = url.split('?').next().unwrap_or(url);
    Some(match (request.method(), path) {
        (Method::Get, "/v1/catalogue/rescan") => status(s),
        (Method::Post, "/v1/catalogue/rescan") => {
            start(s);
            status(s)
        }
        (Method::Post, "/v1/catalogue/rescan/annuler") => {
            cancel(s);
            status(s)
        }
        _ => return None,
    })
}

fn status(s: &Services) -> Reply {
    // Counts over the whole database: long read, never on the connections
    // reserved for opening listings.
    let progress = s
        .readers
        .heavy()
        .rescan_progress()
        .map_err(crate::api::busy)?;
    let state = match &progress {
        _ if PREPARING.load(Ordering::Relaxed) => "preparing",
        None => "idle",
        Some(p) if p.active() => "running",
        Some(p) if p.cancelled => "cancelled",
        Some(_) => "done",
    };
    Ok(json!({ "state": state, "now": now(), "progress": progress }))
}

fn start(s: &Services) {
    if PREPARING.swap(true, Ordering::AcqRel) {
        return;
    }
    let active = s
        .readers
        .get()
        .rescan_progress()
        .ok()
        .flatten()
        .is_some_and(|p| p.active());
    if active {
        PREPARING.store(false, Ordering::Release);
        return;
    }
    let catalogue = s.catalogue.clone();
    let (wake_enrich, wake_meta) = (s.wake_enrich.clone(), s.wake_meta.clone());
    s.rt.spawn(async move {
        let with_tmdb =
            tokio::task::spawn_blocking(|| crate::tmdb::Tmdb::from_keychain().is_some())
                .await
                .unwrap_or(false);
        let mine = MINE.get().cloned().unwrap_or_default();
        let begun = tokio::task::spawn_blocking(move || {
            let cat = catalogue
                .lock()
                .map_err(|_| "catalogue verrouillé".to_owned())?;
            cat.rescan_begin(&mine, with_tmdb, now())
                .map_err(|e| e.to_string())
        })
        .await;
        PREPARING.store(false, Ordering::Release);
        match begun {
            Ok(Ok(total)) => {
                eprintln!("full rescan: {total} listings to reprocess");
                wake_enrich.notify_one();
                wake_meta.notify_one();
            }
            Ok(Err(e)) => eprintln!("rescan: {e}"),
            Err(e) => eprintln!("rescan: {e}"),
        }
    });
}

fn cancel(s: &Services) {
    let catalogue = s.catalogue.clone();
    s.rt.spawn_blocking(move || {
        if let Ok(cat) = catalogue.lock() {
            if let Err(e) = cat.rescan_cancel(now()) {
                eprintln!("rescan: {e}");
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_after_a_full_pass() {
        let p = RescanProgress {
            started_at: 1_000,
            total: 10,
            done: 4,
            finished_at: None,
            cancelled: false,
        };
        assert!(!is_over(&p));
        // TMDB goes through everything again since the start, then the other sources.
        TMDB_BEGAN.store(1_010, Ordering::Relaxed);
        TMDB_ENDED.store(1_100, Ordering::Relaxed);
        META_BEGAN.store(1_005, Ordering::Relaxed);
        assert!(!is_over(&p));
        META_BEGAN.store(1_100, Ordering::Relaxed);
        assert!(is_over(&p));
        let all = RescanProgress { done: 10, ..p };
        assert!(is_over(&all));
    }
}
