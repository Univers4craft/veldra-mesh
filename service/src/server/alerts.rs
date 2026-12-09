//! Alertes du serveur (Réglages › Serveur › Alertes) : le PC relit l'état
//! du relais de temps en temps et prévient, dans les notifications de
//! l'accueil et du système, quand :
//! - le serveur ne répond plus depuis 15 minutes, puis quand il revient ;
//! - il reste moins de 10 Go libres sur son disque ;
//! - une mise à jour du serveur s'est installée, ou a échoué.
//!
//! Chaque alerte se coupe à part. Rien n'est envoyé ailleurs que sur ce PC.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::home::notify;

const FILE: &str = "serveur-alertes.json";
/// Hors ligne depuis au moins ce temps avant de prévenir.
const DOWN_AFTER: u64 = 15 * 60;
/// Disque presque plein en dessous de ce seuil…
const DISK_LOW: u64 = 10 * 1024 * 1024 * 1024;
/// …et de nouveau prévenu seulement après être remonté au-dessus de celui-ci.
const DISK_OK: u64 = 12 * 1024 * 1024 * 1024;
/// Écart entre deux relevés : conteneur (réseau local) et serveur SSH.
const EVERY_DIRECT: Duration = Duration::from_secs(5 * 60);
const EVERY_SSH: Duration = Duration::from_secs(10 * 60);
const LINK: &str = "reglages:s-serveur";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prefs {
    #[serde(default = "yes")]
    #[serde(rename = "hors_ligne")]
    pub offline: bool,
    #[serde(default = "yes")]
    #[serde(rename = "disque")]
    pub disk: bool,
    #[serde(default = "yes")]
    #[serde(rename = "maj")]
    pub update: bool,
}

fn yes() -> bool {
    true
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            offline: true,
            disk: true,
            update: true,
        }
    }
}

fn path() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join(FILE)
}

pub fn prefs() -> Prefs {
    std::fs::read(path())
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

pub fn set_prefs(prefs: &Prefs) -> Result<(), String> {
    let raw = serde_json::to_vec_pretty(prefs).map_err(|e| e.to_string())?;
    veldra_core::fsutil::write_private(&path(), &raw)
        .map_err(|_| "Impossible d'enregistrer les alertes.".to_owned())
}

/// Ce que le PC a déjà vu du serveur, pour ne prévenir qu'une fois.
#[derive(Debug, Default)]
pub struct Watch {
    /// Premier relevé sans réponse de la série en cours.
    down_since: Option<u64>,
    down_told: bool,
    disk_told: bool,
    /// Version (build) vue au relevé précédent.
    build: Option<u64>,
    /// Dernière erreur de mise à jour déjà signalée.
    error_told: String,
    blocked_told: u64,
}

/// Une notification à pousser : code et valeurs.
pub type Alert = (&'static str, Vec<(&'static str, String)>);

impl Watch {
    /// Un relevé : `state` est l'état du relais, ou `None` s'il n'a pas
    /// répondu (ou que son service est arrêté).
    pub fn observe(&mut self, now: u64, state: Option<&Value>, prefs: Prefs) -> Vec<Alert> {
        let mut out = Vec::new();
        let Some(state) = state else {
            let since = *self.down_since.get_or_insert(now);
            if !self.down_told && now.saturating_sub(since) >= DOWN_AFTER {
                self.down_told = true;
                if prefs.offline {
                    let minutes = now.saturating_sub(since) / 60;
                    out.push(("serveur_hors_ligne", vec![("min", minutes.to_string())]));
                }
            }
            return out;
        };
        if self.down_since.take().is_some() && std::mem::take(&mut self.down_told) && prefs.offline
        {
            out.push(("serveur_revenu", vec![]));
        }

        if let Some(free) = state["disk_free"].as_u64() {
            if free < DISK_LOW && !self.disk_told {
                self.disk_told = true;
                if prefs.disk {
                    out.push(("serveur_disque", vec![("free", gigas(free))]));
                }
            } else if free >= DISK_OK {
                self.disk_told = false;
            }
        }

        let update = &state["maj"];
        let build = update["build"]
            .as_u64()
            .or_else(|| state["status"]["build"].as_u64());
        if let Some(build) = build {
            if self.build.is_some_and(|b| build > b) && prefs.update {
                let version = update["serveur_version"]
                    .as_str()
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .or_else(|| {
                        update["commit"]
                            .as_str()
                            .map(|c| c.chars().take(8).collect())
                    })
                    .unwrap_or_else(|| build.to_string());
                out.push(("serveur_maj_ok", vec![("version", version)]));
            }
            self.build = Some(build);
        }
        if update["state"].as_str() == Some("erreur") {
            let message = update["message"].as_str().unwrap_or_default();
            if message != self.error_told {
                self.error_told = message.to_owned();
                if prefs.update {
                    out.push(("serveur_maj_echec", vec![("reason", message.to_owned())]));
                }
            }
        } else {
            self.error_told.clear();
        }
        let blocked = update["bloquee"].as_u64().unwrap_or(0);
        if blocked != 0 && blocked != self.blocked_told && prefs.update {
            out.push(("serveur_maj_annulee", vec![]));
        }
        self.blocked_told = blocked;
        out
    }
}

fn gigas(bytes: u64) -> String {
    let tenths = bytes * 10 / (1024 * 1024 * 1024);
    format!("{},{}", tenths / 10, tenths % 10)
}

/// Relève l'état du serveur tant qu'un serveur est enregistré et installé.
pub fn start() {
    std::thread::Builder::new()
        .name("alertes-serveur".into())
        .spawn(|| {
            let mut watch = Watch::default();
            // Laisse le service finir de démarrer.
            std::thread::sleep(Duration::from_secs(90));
            loop {
                let wait = match super::load() {
                    Some(config) if config.installed || config.kind == super::Kind::Direct => {
                        let state = super::distant::state()
                            .ok()
                            .filter(|s| s["installed"].as_bool() == Some(true))
                            .filter(|s| !s["status"].is_null());
                        if state.as_ref().is_some_and(super::account::outdated) {
                            super::account::push_soon();
                        }
                        let now = crate::import::text::now();
                        for (kind, vars) in watch.observe(now, state.as_ref(), prefs()) {
                            let vars: Vec<(&str, &str)> =
                                vars.iter().map(|(k, v)| (*k, v.as_str())).collect();
                            notify::push(kind, &vars, Some(LINK));
                        }
                        if config.kind == super::Kind::Direct {
                            EVERY_DIRECT
                        } else {
                            EVERY_SSH
                        }
                    }
                    _ => {
                        watch = Watch::default();
                        EVERY_DIRECT
                    }
                };
                std::thread::sleep(wait);
            }
        })
        .ok();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const GB: u64 = 1024 * 1024 * 1024;

    fn kinds(a: &[Alert]) -> Vec<&str> {
        a.iter().map(|(k, _)| *k).collect()
    }

    fn up(build: u64, free: u64) -> Value {
        json!({ "disk_free": free, "status": { "build": build }, "maj": { "build": build, "serveur_version": "1.4.0" } })
    }

    #[test]
    fn offline_after_fifteen_minutes_then_back() {
        let mut w = Watch::default();
        let p = Prefs::default();
        assert!(w.observe(0, Some(&up(1, 50 * GB)), p).is_empty());
        assert!(w.observe(300, None, p).is_empty());
        assert!(w.observe(900, None, p).is_empty());
        assert_eq!(kinds(&w.observe(1200, None, p)), ["serveur_hors_ligne"]);
        assert!(w.observe(1500, None, p).is_empty(), "une seule fois");
        assert_eq!(
            kinds(&w.observe(1800, Some(&up(1, 50 * GB)), p)),
            ["serveur_revenu"]
        );
    }

    #[test]
    fn short_outage_says_nothing() {
        let mut w = Watch::default();
        let p = Prefs::default();
        w.observe(0, None, p);
        assert!(w.observe(600, Some(&up(1, 50 * GB)), p).is_empty());
    }

    #[test]
    fn disk_once_then_rearmed() {
        let mut w = Watch::default();
        let p = Prefs::default();
        let a = w.observe(0, Some(&up(1, 9 * GB)), p);
        assert_eq!(kinds(&a), ["serveur_disque"]);
        assert_eq!(a[0].1[0].1, "9,0");
        assert!(w.observe(1, Some(&up(1, 8 * GB)), p).is_empty());
        assert!(w.observe(2, Some(&up(1, 11 * GB)), p).is_empty());
        assert!(
            w.observe(3, Some(&up(1, 9 * GB)), p).is_empty(),
            "pas remonté assez"
        );
        w.observe(4, Some(&up(1, 13 * GB)), p);
        assert_eq!(
            kinds(&w.observe(5, Some(&up(1, 9 * GB)), p)),
            ["serveur_disque"]
        );
    }

    #[test]
    fn update_installed_and_failure() {
        let mut w = Watch::default();
        let p = Prefs::default();
        assert!(
            w.observe(0, Some(&up(10, 50 * GB)), p).is_empty(),
            "premier relevé"
        );
        let a = w.observe(1, Some(&up(11, 50 * GB)), p);
        assert_eq!(kinds(&a), ["serveur_maj_ok"]);
        assert_eq!(a[0].1[0].1, "1.4.0");
        let err = json!({ "disk_free": 50 * GB, "maj": { "build": 11, "state": "erreur", "message": "signature invalide" } });
        assert_eq!(kinds(&w.observe(2, Some(&err), p)), ["serveur_maj_echec"]);
        assert!(w.observe(3, Some(&err), p).is_empty());
        let rolled = json!({ "disk_free": 50 * GB, "maj": { "build": 11, "bloquee": 12 } });
        assert_eq!(
            kinds(&w.observe(4, Some(&rolled), p)),
            ["serveur_maj_annulee"]
        );
        assert!(w.observe(5, Some(&rolled), p).is_empty());
    }

    #[test]
    fn alerts_muted() {
        let mut w = Watch::default();
        let p = Prefs {
            offline: false,
            disk: false,
            update: false,
        };
        w.observe(0, Some(&up(1, 50 * GB)), p);
        assert!(w.observe(1, Some(&up(2, 5 * GB)), p).is_empty());
        w.observe(2, None, p);
        assert!(w.observe(2000, None, p).is_empty());
        assert!(w.observe(2100, Some(&up(2, 5 * GB)), p).is_empty());
    }
}
