//! Share duration chosen for a download: "share for 2 days",
//! "7 days", "until December 15"… The count starts when the
//! download is finished. Once the duration has elapsed, the supervisor pauses
//! the torrent: it is no longer sent to anyone, and the files
//! stay on disk. "Reshare" restarts the count from zero.
//!
//! With no choice, a download is shared endlessly (as before). All of it
//! is kept on this PC, in `veldra-duree-partage.json`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

const DAY: i64 = 24 * 3600;
/// Longest allowed choice: one year.
pub const MAX_DAYS: u32 = 365;

/// What the user chose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Limit {
    /// That many days after the end of the download.
    #[serde(rename = "jours")]
    Days(u32),
    /// Until this date (Unix seconds).
    #[serde(rename = "jusqua")]
    Until(i64),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub limit: Option<Limit>,
    /// End of the download, or last "Reshare".
    pub finished_at: Option<i64>,
    /// Duration elapsed: paused by the supervisor.
    #[serde(default)]
    pub ended: bool,
}

impl Entry {
    /// Moment when the share stops, if known.
    pub fn deadline(&self) -> Option<i64> {
        match self.limit? {
            Limit::Days(d) => self.finished_at.map(|f| f + i64::from(d) * DAY),
            Limit::Until(t) => Some(t),
        }
    }
}

/// What the interface displays on the download's row.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct SeedInfo {
    /// Number of days chosen (absent for a date).
    pub days: Option<u32>,
    /// Date chosen ("until…").
    pub until: Option<i64>,
    /// End of the share, once the download is finished.
    pub deadline: Option<i64>,
    pub finished_at: Option<i64>,
    pub ended: bool,
}

#[derive(Debug, Default)]
pub struct SeedTimes {
    entries: BTreeMap<String, Entry>,
    file: Option<PathBuf>,
}

pub fn file(torrents_dir: &Path) -> PathBuf {
    torrents_dir.join("veldra-duree-partage.json")
}

impl SeedTimes {
    pub fn load(file: PathBuf) -> Self {
        let entries = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            entries,
            file: Some(file),
        }
    }

    pub fn info(&self, hash: &str) -> Option<SeedInfo> {
        let e = self.entries.get(hash)?;
        e.limit?;
        Some(SeedInfo {
            days: match e.limit {
                Some(Limit::Days(d)) => Some(d),
                _ => None,
            },
            until: match e.limit {
                Some(Limit::Until(t)) => Some(t),
                _ => None,
            },
            deadline: e.deadline(),
            finished_at: e.finished_at,
            ended: e.ended,
        })
    }

    #[cfg(test)]
    pub fn is_ended(&self, hash: &str) -> bool {
        self.entries.get(hash).is_some_and(|e| e.ended)
    }

    /// New choice. `None`: share endlessly. Returns true if the torrent,
    /// stopped by an elapsed duration, must restart.
    pub fn set(&mut self, hash: &str, limit: Option<Limit>, now: i64) -> bool {
        let e = self.entries.entry(hash.to_owned()).or_default();
        e.limit = limit;
        let restart = e.ended && e.deadline().is_none_or(|d| d > now);
        if restart {
            e.ended = false;
        }
        if e.limit.is_none() && e.finished_at.is_none() {
            self.entries.remove(hash);
        }
        self.save();
        restart
    }

    /// "Reshare": the count restarts from now.
    pub fn reshare(&mut self, hash: &str, now: i64) {
        if let Some(e) = self.entries.get_mut(hash) {
            if e.ended {
                e.ended = false;
                e.finished_at = Some(now);
                if matches!(e.limit, Some(Limit::Until(t)) if t <= now) {
                    e.limit = None;
                }
                self.save();
            }
        }
    }

    /// Supervisor pass. `finished`: fingerprints of the finished
    /// downloads. Returns those whose duration has just elapsed, to be
    /// paused.
    pub fn tick(&mut self, finished: &[String], now: i64) -> Vec<String> {
        let mut changed = false;
        let mut stop = Vec::new();
        for hash in finished {
            let e = self.entries.entry(hash.clone()).or_default();
            if e.finished_at.is_none() {
                e.finished_at = Some(now);
                changed = true;
            }
            if !e.ended && e.deadline().is_some_and(|d| d <= now) {
                e.ended = true;
                changed = true;
                stop.push(hash.clone());
            }
        }
        if changed {
            self.save();
        }
        stop
    }

    /// Forgets a removed download.
    pub fn forget(&mut self, hash: &str) {
        if self.entries.remove(hash).is_some() {
            self.save();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(&self.entries) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("share durations not saved: {e}");
                }
            }
            Err(e) => eprintln!("share durations not saved: {e}"),
        }
    }
}

/// Reads the choice sent by the interface: `{"days": 7}`, `{"until": 1765…}`
/// or `{}` for "endless".
pub fn parse(days: Option<u32>, until: Option<i64>, now: i64) -> Result<Option<Limit>, String> {
    match (days, until) {
        (Some(_), Some(_)) => Err("Choisissez une durée ou une date, pas les deux.".into()),
        (Some(d), None) if d == 0 || d > MAX_DAYS => {
            Err(format!("Durée de partage entre 1 et {MAX_DAYS} jours."))
        }
        (Some(d), None) => Ok(Some(Limit::Days(d))),
        (None, Some(t)) if t <= now => Err("Cette date est déjà passée.".into()),
        (None, Some(t)) if t > now + i64::from(MAX_DAYS) * DAY => {
            Err("Date trop lointaine : un an au plus.".into())
        }
        (None, Some(t)) => Ok(Some(Limit::Until(t))),
        (None, None) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("veldra-duree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        file(&dir)
    }

    #[test]
    fn count_starts_at_end_of_download() {
        let mut s = SeedTimes::load(tmp("a"));
        s.set("aa", Some(Limit::Days(2)), 0);
        assert_eq!(s.info("aa").unwrap().deadline, None);
        assert!(s.tick(&["aa".into()], 1000).is_empty());
        assert_eq!(s.info("aa").unwrap().deadline, Some(1000 + 2 * DAY));
        assert!(s.tick(&["aa".into()], 1000 + 2 * DAY - 1).is_empty());
        assert_eq!(
            s.tick(&["aa".into()], 1000 + 2 * DAY),
            vec!["aa".to_string()]
        );
        assert!(s.is_ended("aa"));
        // Only once.
        assert!(s.tick(&["aa".into()], 1000 + 3 * DAY).is_empty());
    }

    #[test]
    fn resharing_restarts_the_count() {
        let mut s = SeedTimes::load(tmp("b"));
        s.set("aa", Some(Limit::Days(1)), 0);
        s.tick(&["aa".into()], 0);
        s.tick(&["aa".into()], DAY);
        assert!(s.is_ended("aa"));
        s.reshare("aa", 5 * DAY);
        assert!(!s.is_ended("aa"));
        assert_eq!(s.info("aa").unwrap().deadline, Some(6 * DAY));
    }

    #[test]
    fn extending_duration_restarts_a_stopped_share() {
        let mut s = SeedTimes::load(tmp("c"));
        s.set("aa", Some(Limit::Days(1)), 0);
        s.tick(&["aa".into()], 0);
        s.tick(&["aa".into()], DAY);
        assert!(s.set("aa", Some(Limit::Days(7)), DAY + 10));
        assert!(!s.is_ended("aa"));
        // Endless: restarts too.
        s.tick(&["aa".into()], 7 * DAY);
        assert!(s.set("aa", None, 8 * DAY));
        assert!(s.info("aa").is_none());
    }

    #[test]
    fn survives_the_restart() {
        let f = tmp("d");
        let mut s = SeedTimes::load(f.clone());
        s.set("aa", Some(Limit::Until(5000)), 0);
        let again = SeedTimes::load(f);
        assert_eq!(again.info("aa").unwrap().until, Some(5000));
    }

    #[test]
    fn bounded_choices() {
        assert_eq!(parse(None, None, 0), Ok(None));
        assert_eq!(parse(Some(7), None, 0), Ok(Some(Limit::Days(7))));
        assert!(parse(Some(0), None, 0).is_err());
        assert!(parse(Some(400), None, 0).is_err());
        assert!(parse(None, Some(10), 100).is_err());
        assert!(parse(Some(1), Some(1000), 0).is_err());
        assert!(parse(None, Some(400 * DAY), 0).is_err());
    }
}
