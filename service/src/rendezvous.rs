//! Rendezvous point of the day: an agreed DHT address where each Veldra
//! software announces itself, and where it therefore finds the others.
//!
//! The address changes every day (UTC) so that a fixed address cannot be
//! watched indefinitely. Without a network word (the default case),
//! this address is computed from the public source code alone: anyone
//! can therefore query the same point on the public mainline DHT and
//! get the list of today's users. Settings › Network
//! allows giving a network word shared only with trusted people:
//! the rendezvous is then no longer computable by whoever does not
//! know it, at the cost of no longer joining the public network by default.

use std::time::{SystemTime, UNIX_EPOCH};

const PREFIX: &str = "veldra:rendez-vous:v1:";

/// DHT address (SHA-1, 20 bytes) of the rendezvous for the given date and
/// network word. Empty word: the usual public network, as before this setting.
pub fn info_hash_for(date: &str, network_key: &str) -> [u8; 20] {
    let value = if network_key.is_empty() {
        format!("{PREFIX}{date}")
    } else {
        format!("{PREFIX}mot:{network_key}:{date}")
    };
    sha1_smol::Sha1::from(value).digest().bytes()
}

pub fn today_info_hash(network_key: &str) -> [u8; 20] {
    info_hash_for(&today_utc(), network_key)
}

/// Date of the day in YYYY-MM-DD format, in UTC.
pub fn today_utc() -> String {
    day_utc(0)
}

/// Date of the previous day (UTC), for whoever announced just before midnight.
pub fn yesterday_utc() -> String {
    day_utc(1)
}

fn day_utc(days_ago: u64) -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let (y, m, d) = civil_from_days((secs / 86_400).saturating_sub(days_ago) as i64);
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since 1970-01-01 → (year, month, day). Algorithm by Howard Hinnant.
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_790), (2026, 12, 3));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn one_address_per_day() {
        assert_ne!(
            info_hash_for("2026-12-03", ""),
            info_hash_for("2026-12-04", "")
        );
        assert_eq!(
            info_hash_for("2026-12-03", ""),
            info_hash_for("2026-12-03", "")
        );
    }

    /// Without a network word, the behavior (and therefore the existing
    /// public network) does not change.
    #[test]
    fn empty_word_unchanged() {
        assert_eq!(
            info_hash_for("2026-12-03", ""),
            sha1_smol::Sha1::from("veldra:rendez-vous:v1:2026-12-03")
                .digest()
                .bytes()
        );
    }

    /// A network word moves the rendezvous, and a different word gives
    /// another address: knowing the format is not enough.
    #[test]
    fn network_word_moves_the_rendezvous() {
        let no_word = info_hash_for("2026-12-03", "");
        let word_a = info_hash_for("2026-12-03", "famille-dupont");
        let word_b = info_hash_for("2026-12-03", "autre-mot");
        assert_ne!(no_word, word_a);
        assert_ne!(word_a, word_b);
        assert_eq!(word_a, info_hash_for("2026-12-03", "famille-dupont"));
    }
}
