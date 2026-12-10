//! What the service knows about each download beyond the engine:
//! holds decided by the supervisor (queue, disk), tracking of
//! peers and verified data, retry attempts after an error.
//!
//! Holds are saved to disk: after a
//! restart, a download set aside for lack of space resumes by itself
//! when the space comes back, instead of staying paused.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use super::webseed::Job;

/// Why the supervisor set a download aside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// Too many simultaneous downloads: it waits its turn.
    File,
    /// Not enough space on the destination disk.
    #[serde(rename = "disque")]
    Disk,
    /// Set aside in the engine while it downloads from its
    /// web sources (see `webseed`). After a restart, it is relaunched.
    Web,
}

impl Hold {
    pub fn state(self) -> &'static str {
        match self {
            Hold::File => "file",
            Hold::Disk => "disque",
            Hold::Web => "actif",
        }
    }
}

/// Tracking of an active download.
#[derive(Debug, Clone)]
pub struct Track {
    /// Start of the active session (add, resume or restart).
    pub since: Instant,
    /// Bytes received and verified since `since`, at the last sample.
    pub checked: u64,
    /// Last time verified data arrived.
    pub verified_at: Option<Instant>,
}

impl Track {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            checked: 0,
            verified_at: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Retry {
    pub attempts: u32,
    pub next_at: Instant,
}

#[derive(Debug, Default)]
pub struct Watch {
    pub holds: BTreeMap<String, Hold>,
    /// Bytes missing on disk, for the "disk" holds.
    pub missing: HashMap<String, u64>,
    pub tracks: HashMap<String, Track>,
    pub retries: HashMap<String, Retry>,
    /// Resumed by hand while they were waiting their turn: never put back in the queue.
    pub forced: HashSet<String>,
    /// Downloads in progress from their web sources.
    pub web: HashMap<String, Arc<Job>>,
    /// Pieces modified on the original site since the torrent was created.
    pub web_stale: HashMap<String, u32>,
    /// Next permitted attempt of the web sources.
    pub web_retry: HashMap<String, Instant>,
    /// Torrents without a web source: no need to re-read their .torrent.
    pub no_web: HashSet<String>,
    file: Option<PathBuf>,
}

impl Watch {
    /// Re-reads the holds saved in `file`.
    pub fn load(file: PathBuf) -> Self {
        let holds = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            holds,
            file: Some(file),
            ..Self::default()
        }
    }

    pub fn hold(&mut self, hash: &str, why: Hold) -> bool {
        let changed = self.holds.insert(hash.to_owned(), why) != Some(why);
        if changed {
            self.save();
        }
        changed
    }

    pub fn release(&mut self, hash: &str) -> Option<Hold> {
        self.missing.remove(hash);
        let was = self.holds.remove(hash);
        if was.is_some() {
            self.save();
        }
        was
    }

    /// Forgets everything about a removed download.
    pub fn forget(&mut self, hash: &str) {
        self.release(hash);
        self.tracks.remove(hash);
        self.retries.remove(hash);
        self.forced.remove(hash);
        self.stop_web(hash);
        self.web_stale.remove(hash);
        self.web_retry.remove(hash);
        self.no_web.remove(hash);
    }

    /// Stops a web download in progress (pause or removal requested).
    pub fn stop_web(&mut self, hash: &str) {
        if let Some(job) = self.web.remove(hash) {
            job.cancel();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(&self.holds) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("holds not saved: {e}");
                }
            }
            Err(e) => eprintln!("holds not saved: {e}"),
        }
    }
}

pub fn holds_file(torrents_dir: &Path) -> PathBuf {
    torrents_dir.join("veldra-attente.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_items_survive_the_restart() {
        let dir = std::env::temp_dir().join(format!("veldra-watch-{}", std::process::id()));
        let file = holds_file(&dir);
        let mut w = Watch::load(file.clone());
        assert!(w.hold("aa", Hold::Disk));
        assert!(!w.hold("aa", Hold::Disk));
        w.hold("bb", Hold::File);
        w.release("bb");
        let again = Watch::load(file);
        assert_eq!(again.holds.get("aa"), Some(&Hold::Disk));
        assert!(!again.holds.contains_key("bb"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unreadable_file_ignored() {
        let dir = std::env::temp_dir().join(format!("veldra-watch2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = holds_file(&dir);
        std::fs::write(&file, b"{pas du json").unwrap();
        assert!(Watch::load(file).holds.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
