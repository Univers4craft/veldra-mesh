//! Point de rendez-vous du jour : une adresse DHT convenue où chaque logiciel
//! Veldra s'annonce, et où il trouve donc les autres.
//!
//! L'adresse change chaque jour (UTC) pour qu'on ne puisse pas surveiller
//! indéfiniment une adresse fixe. Sans mot de réseau (le cas par défaut),
//! cette adresse se calcule depuis le seul code source public : n'importe
//! qui peut donc interroger le même point sur le DHT mainline public et
//! obtenir la liste des utilisateurs d'aujourd'hui. Réglages › Réseau
//! permet de donner un mot de réseau partagé seulement avec des personnes
//! de confiance : le rendez-vous ne devient plus calculable par qui ne le
//! connaît pas, au prix de ne plus rejoindre le réseau public par défaut.

use std::time::{SystemTime, UNIX_EPOCH};

const PREFIX: &str = "veldra:rendez-vous:v1:";

/// Adresse DHT (SHA-1, 20 octets) du rendez-vous pour la date et le mot de
/// réseau donnés. Mot vide : réseau public habituel, comme avant ce réglage.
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

    /// Sans mot de réseau, le comportement (et donc le réseau public
    /// existant) ne change pas.
    #[test]
    fn empty_word_unchanged() {
        assert_eq!(
            info_hash_for("2026-12-03", ""),
            sha1_smol::Sha1::from("veldra:rendez-vous:v1:2026-12-03")
                .digest()
                .bytes()
        );
    }

    /// Un mot de réseau déplace le rendez-vous, et un mot différent donne
    /// une autre adresse : il ne suffit pas de connaître le format.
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
