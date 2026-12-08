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
pub struct MajServeur {
    /// Installer tout seul une version vérifiée (sinon : bouton « Installer »
    /// dans l'application).
    pub auto: bool,
    /// Installer seulement la nuit, entre 3 h et 5 h (heure du serveur).
    pub nuit: bool,
}

impl Default for MajServeur {
    fn default() -> Self {
        Self {
            auto: true,
            nuit: true,
        }
    }
}

/// Heures (début compris, fin exclue) de la fenêtre de nuit.
pub const NUIT: (u32, u32) = (3, 5);

impl MajServeur {
    /// Peut-on installer maintenant, à l'heure locale `hour` ?
    pub fn now_ok(&self, hour: u32) -> bool {
        !self.nuit || (NUIT.0..NUIT.1).contains(&hour)
    }
}

/// Profils de ressources proposés.
pub const PROFILS: [&str; 4] = ["petit", "normal", "libre", "perso"];

/// Limites du serveur. Le profil donne les valeurs ; « perso » garde celles
/// choisies à la main.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ressources {
    pub profil: String,
    /// Mémoire maximale en Mo (0 = sans limite). Au-delà, le service vide
    /// ses caches et refuse les nouveaux téléchargements.
    pub memoire_mo: u32,
    /// Cœurs du processeur utilisés (0 = tous).
    pub coeurs: u8,
    /// Torrents actifs en même temps.
    pub torrents: u8,
    /// Connexions aux autres pairs, au total.
    pub connexions: u16,
}

impl Default for Ressources {
    fn default() -> Self {
        Self::of("normal")
    }
}

impl Ressources {
    /// Valeurs d'un profil.
    pub fn of(profil: &str) -> Self {
        let (memoire_mo, coeurs, torrents, connexions) = match profil {
            "petit" => (512, 1, 3, 60),
            "libre" => (0, 0, 20, 1000),
            _ => (2048, 2, 8, 300),
        };
        Self {
            profil: if PROFILS.contains(&profil) {
                profil
            } else {
                "normal"
            }
            .into(),
            memoire_mo,
            coeurs,
            torrents,
            connexions,
        }
    }

    pub fn sanitized(self) -> Self {
        if self.profil != "perso" {
            return Self::of(&self.profil);
        }
        Self {
            profil: self.profil,
            memoire_mo: if self.memoire_mo == 0 {
                0
            } else {
                self.memoire_mo.clamp(256, 65_536)
            },
            coeurs: self.coeurs.min(64),
            torrents: self.torrents.clamp(1, 50),
            connexions: self.connexions.clamp(20, 2000),
        }
    }
}

/// Accès à la page web du serveur.
pub const ACCES: [&str; 3] = ["public", "reseau", "tunnel"];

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
    pub acces: String,
}

impl Default for PageWeb {
    fn default() -> Self {
        Self {
            active: false,
            acces: "public".into(),
        }
    }
}

impl PageWeb {
    pub fn sanitized(mut self) -> Self {
        if !ACCES.contains(&self.acces.as_str()) {
            self.acces = "public".into();
        }
        self
    }

    /// Seulement sur le serveur lui-même (tunnel SSH).
    pub fn tunnel(&self) -> bool {
        self.acces == "tunnel"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fenetre_de_nuit() {
        let m = MajServeur::default();
        assert!(!m.now_ok(2));
        assert!(m.now_ok(3));
        assert!(m.now_ok(4));
        assert!(!m.now_ok(5));
        let aussitot = MajServeur { nuit: false, ..m };
        assert!(aussitot.now_ok(14));
    }

    #[test]
    fn profils_et_valeurs_hors_limites() {
        assert_eq!(Ressources::of("petit").memoire_mo, 512);
        assert_eq!(Ressources::of("inconnu").profil, "normal");
        // Un profil fixe reprend toujours ses valeurs.
        let r = Ressources {
            torrents: 40,
            ..Ressources::of("petit")
        }
        .sanitized();
        assert_eq!(r.torrents, 3);
        let r = Ressources {
            profil: "perso".into(),
            memoire_mo: 10,
            coeurs: 200,
            torrents: 0,
            connexions: 5,
        }
        .sanitized();
        assert_eq!(
            (r.memoire_mo, r.coeurs, r.torrents, r.connexions),
            (256, 64, 1, 20)
        );
    }

    #[test]
    fn page_web_acces_inconnu() {
        let p = PageWeb {
            active: true,
            acces: "internet".into(),
        }
        .sanitized();
        assert_eq!(p.acces, "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true}"#).unwrap();
        assert!(p.active && p.acces == "public");
        let p: PageWeb = serde_json::from_str(r#"{"active":true,"acces":"tunnel"}"#).unwrap();
        assert!(p.sanitized().tunnel());
    }
}
