//! Planning de vitesse (Réglages > Téléchargements) : selon le jour et
//! l'heure, le moteur torrent applique soit les limites habituelles, soit un
//! second jeu de limites, plus basses en général (par exemple : pleine
//! vitesse la nuit, limitée en journée).
//!
//! La grille compte 7 × 24 cases d'une heure, du lundi 0 h au dimanche 23 h,
//! en heure locale du PC. Le service réévalue la limite chaque minute.

use serde::{Deserialize, Serialize};

/// Nombre de cases de la grille : 7 jours × 24 heures.
pub const SLOTS: usize = 7 * 24;
/// Case aux limites habituelles.
const NORMAL: char = '0';
/// Case aux limites du planning.
const LIMITED: char = '1';

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpeedSchedule {
    /// Désactivé par défaut : seules les limites habituelles comptent.
    pub enabled: bool,
    /// Une lettre par heure, lundi 0 h en premier : « 0 » = limites
    /// habituelles, « 1 » = limites du planning.
    pub hours: String,
    /// Limites des heures « limitées », en Ko/s ; 0 = illimité.
    pub download_limit_kib: u32,
    pub upload_limit_kib: u32,
}

impl Default for SpeedSchedule {
    /// Proposition de départ, inactive : limité de 8 h à 23 h tous les jours.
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

/// Limites en vigueur à un moment donné, en Ko/s (0 = illimité).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ActiveLimits {
    pub download_limit_kib: u32,
    pub upload_limit_kib: u32,
    /// Vrai si ce sont les limites du planning.
    pub scheduled: bool,
}

impl SpeedSchedule {
    /// Vrai si la case du jour (`weekday` : 0 = lundi … 6 = dimanche) et de
    /// l'heure (0 … 23) est « limitée ».
    pub fn is_limited(&self, weekday: u32, hour: u32) -> bool {
        if weekday > 6 || hour > 23 {
            return false;
        }
        let i = (weekday * 24 + hour) as usize;
        self.hours.as_bytes().get(i) == Some(&(LIMITED as u8))
    }

    /// Corrige une grille abîmée (fichier modifié à la main) : lettres
    /// inconnues ramenées à « 0 », longueur ramenée à 168 cases.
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
    fn grille_par_defaut() {
        let s = SpeedSchedule::default();
        assert!(!s.enabled);
        assert_eq!(s.hours.len(), SLOTS);
        // Nuit à pleine vitesse, journée limitée, tous les jours.
        for day in 0..7 {
            assert!(!s.is_limited(day, 3));
            assert!(!s.is_limited(day, 7));
            assert!(s.is_limited(day, 8));
            assert!(s.is_limited(day, 22));
            assert!(!s.is_limited(day, 23));
        }
    }

    #[test]
    fn case_selon_jour_et_heure() {
        let mut hours = "0".repeat(SLOTS);
        // Mercredi 14 h et dimanche 23 h.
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
        // Hors grille : jamais limité.
        assert!(!s.is_limited(7, 0));
        assert!(!s.is_limited(0, 24));
    }

    #[test]
    fn grille_abimee_corrigee() {
        let s = SpeedSchedule {
            hours: "1x1".into(),
            download_limit_kib: u32::MAX,
            ..SpeedSchedule::default()
        }
        .sanitized(1000);
        assert_eq!(s.hours.len(), SLOTS);
        assert!(s.hours.starts_with("101000"));
        assert_eq!(s.download_limit_kib, 1000);
        let trop_longue = SpeedSchedule {
            hours: "1".repeat(500),
            ..SpeedSchedule::default()
        }
        .sanitized(1000);
        assert_eq!(trop_longue.hours.len(), SLOTS);
    }
}
