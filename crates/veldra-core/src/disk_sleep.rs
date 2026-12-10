//! Disk sleep (relay on a NAS or small server, Settings › Server):
//! the relay groups its work on the disk into one short session every
//! `every_hours` hours, so that the disks can sleep between
//! two. The service itself is in `veldrad` (module `disk_sleep`).

use serde::{Deserialize, Serialize};

/// Offered intervals between two sessions, in hours.
pub const HOURS: [u8; 7] = [1, 2, 3, 4, 6, 12, 24];
const DEFAULT_HOURS: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskSleep {
    /// Disabled by default: the relay works continuously.
    pub active: bool,
    pub every_hours: u8,
    /// True: torrents stay shared between two sessions (a
    /// download wakes the disk). False: sharing is paused.
    pub seed_between: bool,
}

impl Default for DiskSleep {
    fn default() -> Self {
        Self {
            active: false,
            every_hours: DEFAULT_HOURS,
            seed_between: true,
        }
    }
}

impl DiskSleep {
    pub fn sanitized(mut self) -> Self {
        if !HOURS.contains(&self.every_hours) {
            self.every_hours = DEFAULT_HOURS;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_list_gap_corrected() {
        let v = DiskSleep {
            every_hours: 5,
            ..DiskSleep::default()
        }
        .sanitized();
        assert_eq!(v.every_hours, DEFAULT_HOURS);
        let v = DiskSleep {
            every_hours: 12,
            ..DiskSleep::default()
        }
        .sanitized();
        assert_eq!(v.every_hours, 12);
    }

    #[test]
    fn old_file_without_disk_sleep() {
        let v: DiskSleep = serde_json::from_str("{}").unwrap();
        assert_eq!(v, DiskSleep::default());
    }
}
