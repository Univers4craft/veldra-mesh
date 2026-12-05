//! Point de rendez-vous du jour : une adresse DHT convenue où chaque logiciel
//! Veldra s'annonce, et où il trouve donc les autres.
//!
//! L'adresse change chaque jour (UTC) pour qu'on ne puisse pas surveiller
//! indéfiniment une adresse fixe.

use std::time::{SystemTime, UNIX_EPOCH};

const PREFIX: &str = "veldra:rendez-vous:v1:";

/// Adresse DHT (SHA-1, 20 octets) du rendez-vous pour la date donnée.
pub fn info_hash_for(date: &str) -> [u8; 20] {
    sha1_smol::Sha1::from(format!("{PREFIX}{date}"))
        .digest()
        .bytes()
}

pub fn today_info_hash() -> [u8; 20] {
    info_hash_for(&today_utc())
}

/// Date du jour au format AAAA-MM-JJ, en UTC.
pub fn today_utc() -> String {
    day_utc(0)
}

/// Date de la veille (UTC), pour qui s'est annoncé juste avant minuit.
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

/// Jours depuis 1970-01-01 → (année, mois, jour). Algorithme de Howard Hinnant.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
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
    fn dates_connues() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(20_790), (2026, 12, 3));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
    }

    #[test]
    fn une_adresse_par_jour() {
        assert_ne!(info_hash_for("2026-12-03"), info_hash_for("2026-12-04"));
        assert_eq!(info_hash_for("2026-12-03"), info_hash_for("2026-12-03"));
    }
}
