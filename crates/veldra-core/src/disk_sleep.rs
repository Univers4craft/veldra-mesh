//! Veille des disques (relais sur NAS ou petit serveur, Réglages › Serveur) :
//! le relais regroupe son travail sur le disque en une courte séance toutes
//! les `every_hours` heures, pour que les disques puissent s'endormir entre
//! deux. Le service lui-même est dans `veldrad` (module `veille`).

use serde::{Deserialize, Serialize};

/// Écarts proposés entre deux séances, en heures.
pub const HOURS: [u8; 7] = [1, 2, 3, 4, 6, 12, 24];
const DEFAULT_HOURS: u8 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DiskSleep {
    /// Désactivée par défaut : le relais travaille au fil de l'eau.
    pub active: bool,
    pub every_hours: u8,
    /// Vrai : les torrents restent partagés entre deux séances (un
    /// téléchargement réveille le disque). Faux : partage en pause.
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
