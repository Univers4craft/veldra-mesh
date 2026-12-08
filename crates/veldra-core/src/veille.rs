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
pub struct Veille {
    /// Désactivée par défaut : le relais travaille au fil de l'eau.
    pub active: bool,
    pub every_hours: u8,
    /// Vrai : les torrents restent partagés entre deux séances (un
    /// téléchargement réveille le disque). Faux : partage en pause.
    pub seed_between: bool,
}

impl Default for Veille {
    fn default() -> Self {
        Self {
            active: false,
            every_hours: DEFAULT_HOURS,
            seed_between: true,
        }
    }
}

impl Veille {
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
    fn ecart_hors_liste_corrige() {
        let v = Veille {
            every_hours: 5,
            ..Veille::default()
        }
        .sanitized();
        assert_eq!(v.every_hours, DEFAULT_HOURS);
        let v = Veille {
            every_hours: 12,
            ..Veille::default()
        }
        .sanitized();
        assert_eq!(v.every_hours, 12);
    }

    #[test]
    fn ancien_fichier_sans_veille() {
        let v: Veille = serde_json::from_str("{}").unwrap();
        assert_eq!(v, Veille::default());
    }
}
