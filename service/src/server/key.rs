//! Copy of the server key kept on this PC (Settings › Server › Server
//! key). Refreshed at most once a day when the server state is read, in a
//! file readable by this account only, next to this PC's keys
//! (`serveur-cle.json`): as protected as they are.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;
use veldra_core::server_key::ServerKeys;
use veldra_core::{fsutil, paths};

const FILE: &str = "serveur-cle.json";
const EVERY: u64 = 24 * 3600;
static RUNNING: AtomicBool = AtomicBool::new(false);

fn path() -> std::path::PathBuf {
    paths::data_dir().join(FILE)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The copy kept on this PC, if it is readable.
pub fn copy() -> Option<ServerKeys> {
    let raw = std::fs::read(path()).ok()?;
    serde_json::from_slice::<ServerKeys>(&raw)
        .ok()?
        .checked()
        .ok()
}

pub fn keep_copy(keys: &ServerKeys) {
    match serde_json::to_vec(keys) {
        Ok(raw) => {
            if let Err(e) = fsutil::write_private(&path(), &raw) {
                eprintln!("server key: copy not kept: {e}");
            }
        }
        Err(e) => eprintln!("server key: {e}"),
    }
}

/// Fingerprint and date of the copy of this PC.
pub fn info() -> serde_json::Value {
    match copy() {
        Some(k) => json!({
            "copie": true,
            "fingerprint": k.fingerprint,
            "created_at": k.created_at,
            "host": k.host,
        }),
        None => json!({ "copie": false }),
    }
}

/// Refreshes the copy in the background if it is more than a day old.
pub fn refresh_copy_soon() {
    let fresh = copy().is_some_and(|k| now().saturating_sub(k.created_at) < EVERY);
    if fresh || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        match super::distant::export_keys() {
            Ok(keys) => keep_copy(&keys),
            Err(e) => eprintln!("server key: copy impossible: {e}"),
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
}
