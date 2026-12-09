//! Réglages propres au serveur (relais Docker, NAS ou Linux), changés depuis
//! Réglages › Serveur de l'application :
//!
//! - ses mises à jour, indépendantes de l'application (`MajServeur`) ;
//! - ses ressources, pour les petits NAS (`Ressources`) ;
//! - sa page web (`PageWeb`).

use serde::{Deserialize, Serialize};

/// Mises à jour du serveur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerUpdate {
    /// Installer tout seul une version vérifiée (sinon : bouton « Installer »
    /// dans l'application).
    pub auto: bool,
    /// Installer seulement la nuit, entre 3 h et 5 h (heure du serveur).
    #[serde(rename = "nuit")]
    pub night: bool,
}

impl Default for ServerUpdate {
    fn default() -> Self {
        Self {
            auto: true,
            night: true,
        }
    }
}

/// Heures (début compris, fin exclue) de la fenêtre de nuit.
pub const NIGHT: (u32, u32) = (3, 5);

impl ServerUpdate {
    /// Peut-on installer maintenant, à l'heure locale `hour` ?
    pub fn now_ok(&self, hour: u32) -> bool {
        !self.night || (NIGHT.0..NIGHT.1).contains(&hour)
    }
}

/// Profils de ressources proposés.
pub const PROFILES: [&str; 4] = ["petit", "normal", "libre", "perso"];

/// Limites du serveur. Le profil donne les valeurs ; « perso » garde celles
/// choisies à la main.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Resources {
    #[serde(rename = "profil")]
    pub profile: String,
    /// Mémoire maximale en Mo (0 = sans limite). Au-delà, le service vide
    /// ses caches et refuse les nouveaux téléchargements.
    #[serde(rename = "memoire_mo")]
    pub memory_mb: u32,
    /// Cœurs du processeur utilisés (0 = tous).
    #[serde(rename = "coeurs")]
    pub cores: u8,
    /// Torrents actifs en même temps.
    pub torrents: u8,
    /// Connexions aux autres pairs, au total.
    pub connexions: u16,
}

impl Default for Resources {
    fn default() -> Self {
        Self::of("normal")
    }
}

impl Resources {
    /// Valeurs d'un profil.
    pub fn of(profile: &str) -> Self {
        let (memory_mb, cores, torrents, connexions) = match profile {
            "petit" => (512, 1, 3, 60),
            "libre" => (0, 0, 20, 1000),
            _ => (2048, 2, 8, 300),
        };
        Self {
            profile: if PROFILES.contains(&profile) {
                profile
            } else {
                "normal"
            }
            .into(),
            memory_mb,
            cores,
            torrents,
            connexions,
        }
    }

    pub fn sanitized(self) -> Self {
        if self.profile != "perso" {
            return Self::of(&self.profile);
        }
        Self {
            profile: self.profile,
            memory_mb: if self.memory_mb == 0 {
                0
            } else {
                self.memory_mb.clamp(256, 65_536)
            },
            cores: self.cores.min(64),
            torrents: self.torrents.clamp(1, 50),
            connexions: self.connexions.clamp(20, 2000),
        }
    }
}

/// Accès à la page web du serveur.
pub const ACCESS: [&str; 3] = ["public", "reseau", "tunnel"];

/// Page web du serveur, allumée ou éteinte depuis l'application.
///
/// - `public` (par défaut, choix de damien) : joignable par l'adresse du
///   serveur depuis Internet, en HTTPS (certificat du serveur, empreinte
///   affichée dans l'application), essais de connexion limités.
/// - `tunnel` : la page n'écoute que sur le serveur lui-même (127.0.0.1) ;
///   l'application l'ouvre par un tunnel SSH chiffré (lien
///   `http://localhost:…` sur le PC). Rien n'est ouvert sur Internet.
/// - `reseau` : la page écoute sur le réseau local et Tailscale (conteneur
///   Docker, NAS, serveur de la maison) ; toute autre adresse est refusée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PageWeb {
    pub active: bool,
    #[serde(rename = "acces")]
    pub access: String,
}

impl Default for PageWeb {
    fn default() -> Self {
        Self {
            active: false,
            access: "public".into(),
        }
    }
}

impl PageWeb {
    pub fn sanitized(mut self) -> Self {
        if !ACCESS.contains(&self.access.as_str()) {
            self.access = "public".into();
        }
        self
    }

    /// Seulement sur le serveur lui-même (tunnel SSH).
    pub fn tunnel(&self) -> bool {
        self.access == "tunnel"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn night_window() {
        let m = ServerUpdate::default();
        assert!(!m.now_ok(2));
        assert!(m.now_ok(3));
        assert!(m.now_ok(4));
        assert!(!m.now_ok(5));
        let immediately = ServerUpdate { night: false, ..m };
        assert!(immediately.now_ok(14));
    }

    #[test]
    fn profiles_and_out_of_range_values() {
        assert_eq!(Resources::of("petit").memory_mb, 512);
        assert_eq!(Resources::of("inconnu").profile, "normal");
        // Un profil fixe reprend toujours ses valeurs.
        let r = Resources {
            torrents: 40,
            ..Resources::of("petit")
        }
        .sanitized();
        assert_eq!(r.torrents, 3);
        let r = Resources {
            profile: "perso".into(),
            memory_mb: 10,
            cores: 200,
            torrents: 0,
            connexions: 5,
        }
        .sanitized();
        assert_eq!(
            (r.memory_mb, r.cores, r.torrents, r.connexions),
            (256, 64, 1, 20)
        );
    }

    #[test]
    fn web_page_unknown_access() {
        let p = PageWeb {
            active: true,
            access: "internet".into(),
        }
        .sanitized();
        assert_eq!(p.access, "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true}"#).unwrap();
        assert!(p.active && p.access == "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true,"acces":"tunnel"}"#).unwrap();
        assert!(p.sanitized().tunnel());
    }
}
