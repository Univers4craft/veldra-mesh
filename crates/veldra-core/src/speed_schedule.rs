//! Speed schedule (Settings > Downloads): depending on the day and
//! the hour, the torrent engine applies either the usual limits, or a
//! second set of limits, usually lower (for example: full
//! speed at night, limited during the day).
//!
//! The grid has 7 × 24 one-hour cells, from Monday 0:00 to Sunday 23:00,
//! in the PC's local time. The service re-evaluates the limit every minute.

use serde::{Deserialize, Serialize};

/// Number of cells in the grid: 7 days × 24 hours.
pub const SLOTS: usize = 7 * 24;
/// Cell with the usual limits.
const NORMAL: char = '0';
/// Cell with the schedule limits.
const LIMITED: char = '1';

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedSchedule {
    /// Disabled by default: only the usual limits count.
    pub enabled: bool,
    /// One letter per hour, Monday 0:00 first: "0" = usual
    /// limits, "1" = schedule limits.
    pub hours: String,
    /// Limits of the "limited" hours, in KB/s; 0 = unlimited.
    pub download_limit_kib: u32,
    pub upload_limit_kib: u32,
}

impl Default for SpeedSchedule {
    /// Starting proposal, inactive: limited from 8:00 to 23:00 every day.
    fn default() -> Self {
        Self {
            enabled: false,
            hours: default_hours(),
            download_limit_kib: 1024,
            upload_limit_kib: 256,
        }
    }
}

fn default_hours() -> String {
    (0..SLOTS)
        .map(|i| {
            if (8..23).contains(&(i % 24)) {
                LIMITED
            } else {
                NORMAL
            }
        })
        .collect()
}

/// Limits in force at a given moment, in KB/s (0 = unlimited).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActiveLimits {
    pub download_limit_kib: u32,
    pub upload_limit_kib: u32,
    /// True if these are the schedule limits.
    pub scheduled: bool,
}

impl SpeedSchedule {
    /// True if the cell of the day (`weekday`: 0 = Monday ... 6 = Sunday) and of
    /// the hour (0 ... 23) is "limited".
    pub fn is_limited(&self, weekday: u32, hour: u32) -> bool {
        if weekday > 6 || hour > 23 {
            return false;
        }
        let i = (weekday * 24 + hour) as usize;
        self.hours.as_bytes().get(i) == Some(&(LIMITED as u8))
    }

    /// Fixes a damaged grid (file edited by hand): unknown letters
    /// reset to "0", length reset to 168 cells.
    pub fn sanitized(mut self, max_kib: u32) -> Self {
        let mut hours: String = self
            .hours
            .chars()
            .take(SLOTS)
            .map(|c| if c == LIMITED { LIMITED } else { NORMAL })
            .collect();
        while hours.len() < SLOTS {
            hours.push(NORMAL);
        }
        self.hours = hours;
        self.download_limit_kib = self.download_limit_kib.min(max_kib);
        self.upload_limit_kib = self.upload_limit_kib.min(max_kib);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_grid() {
        let s = SpeedSchedule::default();
        assert!(!s.enabled);
        assert_eq!(s.hours.len(), SLOTS);
        // Night at full speed, day limited, every day.
        for day in 0..7 {
            assert!(!s.is_limited(day, 3));
            assert!(!s.is_limited(day, 7));
            assert!(s.is_limited(day, 8));
            assert!(s.is_limited(day, 22));
            assert!(!s.is_limited(day, 23));
        }
    }

    #[test]
    fn cell_by_day_and_hour() {
        let mut hours = "0".repeat(SLOTS);
        // Wednesday 2 pm and Sunday 11 pm.
        hours.replace_range(2 * 24 + 14..2 * 24 + 15, "1");
        hours.replace_range(SLOTS - 1.., "1");
        let s = SpeedSchedule {
            enabled: true,
            hours,
            ..SpeedSchedule::default()
        };
        assert!(s.is_limited(2, 14));
        assert!(!s.is_limited(2, 13));
        assert!(!s.is_limited(3, 14));
        assert!(s.is_limited(6, 23));
        assert!(!s.is_limited(0, 0));
        // Outside the grid: never limited.
        assert!(!s.is_limited(7, 0));
        assert!(!s.is_limited(0, 24));
    }

    #[test]
    fn damaged_grid_corrected() {
        let s = SpeedSchedule {
            hours: "1x1".into(),
            download_limit_kib: u32::MAX,
            ..SpeedSchedule::default()
        }
        .sanitized(1000);
        assert_eq!(s.hours.len(), SLOTS);
        assert!(s.hours.starts_with("101000"));
        assert_eq!(s.download_limit_kib, 1000);
        let too_long = SpeedSchedule {
            hours: "1".repeat(500),
            ..SpeedSchedule::default()
        }
        .sanitized(1000);
        assert_eq!(too_long.hours.len(), SLOTS);
    }
}
