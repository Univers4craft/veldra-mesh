//! Objectifs de partage (appli de l'accueil) : un ratio et/ou une durée de
//! partage à atteindre pour chaque téléchargement fini. Une fois atteint,
//! l'utilisateur est prévenu et, s'il l'a choisi, le torrent se met en pause.
//! Un objectif propre à un torrent remplace l'objectif général.
//!
//! Le moteur oublie les octets envoyés à chaque redémarrage : on les cumule
//! ici, dans `objectifs.json`, avec le temps passé en partage.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::torrent::TorrentInfo;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq)]
pub struct Target {
    /// 0 : pas d'objectif de ratio.
    #[serde(default)]
    pub ratio: f64,
    /// 0 : pas d'objectif de durée.
    #[serde(default)]
    pub hours: u32,
}

impl Target {
    fn is_set(&self) -> bool {
        self.ratio > 0.0 || self.hours > 0
    }

    fn sanitized(self) -> Self {
        Self {
            ratio: if self.ratio.is_finite() {
                self.ratio.clamp(0.0, 100.0)
            } else {
                0.0
            },
            hours: self.hours.min(24 * 365),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
struct Stat {
    uploaded: u64,
    /// Dernière valeur lue dans le moteur (pour cumuler la différence).
    last: u64,
    seeded_secs: u64,
    reached: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rules {
    pub target: Target,
    /// « notifier » ou « pause ».
    pub action: String,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            target: Target {
                ratio: 1.0,
                hours: 0,
            },
            action: "notifier".into(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    rules: Rules,
    #[serde(default)]
    overrides: BTreeMap<String, Target>,
    #[serde(default)]
    stats: BTreeMap<String, Stat>,
}

/// Une ligne de l'appli.
#[derive(Debug, Serialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub total_bytes: u64,
    pub uploaded_bytes: u64,
    pub ratio: f64,
    pub seeded_secs: u64,
    pub target: Target,
    pub own_target: bool,
    /// Avancement vers l'objectif (0 à 1).
    pub progress: f64,
    pub reached: bool,
    pub seeding: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub rules: Rules,
    pub items: Vec<Item>,
}

pub struct Goals {
    state: Mutex<State>,
    file: Option<PathBuf>,
}

impl Goals {
    pub fn open(file: PathBuf) -> Self {
        let state = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            state: Mutex::new(state),
            file: Some(file),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            state: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, state: &State) {
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_vec(state)) {
            super::write_file(file, &json);
        }
    }

    pub fn set_rules(&self, mut rules: Rules) -> Result<(), String> {
        if !matches!(rules.action.as_str(), "notifier" | "pause") {
            return Err("Action inconnue.".into());
        }
        rules.target = rules.target.sanitized();
        let mut state = self.lock();
        state.rules = rules;
        // Nouvel objectif : chaque torrent peut l'atteindre à nouveau.
        state.stats.values_mut().for_each(|s| s.reached = false);
        self.save(&state);
        Ok(())
    }

    /// Objectif propre à un torrent ; `None` revient à l'objectif général.
    pub fn set_override(&self, id: &str, target: Option<Target>) {
        let mut state = self.lock();
        match target.map(Target::sanitized) {
            Some(t) => state.overrides.insert(id.to_owned(), t),
            None => state.overrides.remove(id),
        };
        if let Some(s) = state.stats.get_mut(id) {
            s.reached = false;
        }
        self.save(&state);
    }

    /// Un passage (toutes les `elapsed` secondes) : cumule l'envoi et le
    /// temps de partage, et renvoie les torrents qui viennent d'atteindre
    /// leur objectif, avec l'action voulue.
    pub fn tick(
        &self,
        items: &[TorrentInfo],
        seeding: &dyn Fn(&str) -> bool,
        elapsed: u64,
    ) -> (Vec<(String, String)>, bool) {
        let mut state = self.lock();
        let mut reached = Vec::new();
        let State {
            rules,
            overrides,
            stats,
        } = &mut *state;
        for item in items.iter().filter(|i| i.state == "termine") {
            let s = stats.entry(item.id.clone()).or_default();
            let delta = if item.uploaded_bytes >= s.last {
                item.uploaded_bytes - s.last
            } else {
                item.uploaded_bytes
            };
            s.uploaded += delta;
            s.last = item.uploaded_bytes;
            if seeding(&item.id) {
                s.seeded_secs += elapsed;
            }
            let target = overrides.get(&item.id).copied().unwrap_or(rules.target);
            if !s.reached && target.is_set() && progress(s, item.total_bytes, target) >= 1.0 {
                s.reached = true;
                reached.push((item.id.clone(), item.name.clone()));
            }
        }
        // Torrents retirés : on oublie leurs chiffres.
        stats.retain(|id, _| items.iter().any(|i| &i.id == id));
        overrides.retain(|id, _| items.iter().any(|i| &i.id == id));
        let pause = rules.action == "pause";
        self.save(&state);
        (reached, pause)
    }

    pub fn report(&self, items: &[TorrentInfo], seeding: &dyn Fn(&str) -> bool) -> Report {
        let state = self.lock();
        let items = items
            .iter()
            .filter(|i| i.state == "termine" || state.stats.contains_key(&i.id))
            .map(|i| {
                let stat = state.stats.get(&i.id).cloned().unwrap_or_default();
                let own = state.overrides.get(&i.id).copied();
                let target = own.unwrap_or(state.rules.target);
                let uploaded = stat.uploaded.max(i.uploaded_bytes);
                Item {
                    id: i.id.clone(),
                    name: i.name.clone(),
                    total_bytes: i.total_bytes,
                    uploaded_bytes: uploaded,
                    ratio: ratio(uploaded, i.total_bytes),
                    seeded_secs: stat.seeded_secs,
                    target,
                    own_target: own.is_some(),
                    progress: if target.is_set() {
                        progress(&stat, i.total_bytes, target).min(1.0)
                    } else {
                        0.0
                    },
                    reached: stat.reached,
                    seeding: seeding(&i.id),
                }
            })
            .collect();
        Report {
            rules: state.rules.clone(),
            items,
        }
    }
}

fn ratio(uploaded: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        uploaded as f64 / total as f64
    }
}

/// Avancement : le premier des deux objectifs atteint suffit.
fn progress(s: &Stat, total: u64, t: Target) -> f64 {
    let by_ratio = (t.ratio > 0.0).then(|| ratio(s.uploaded, total) / t.ratio);
    let by_time = (t.hours > 0).then(|| s.seeded_secs as f64 / (f64::from(t.hours) * 3600.0));
    match (by_ratio, by_time) {
        (Some(a), Some(b)) => a.max(b),
        (Some(a), None) | (None, Some(a)) => a,
        (None, None) => 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, uploaded: u64) -> TorrentInfo {
        let mut t = crate::torrent::info::pending(id, "Film", None, std::time::Duration::ZERO);
        t.state = "termine";
        t.total_bytes = 1000;
        t.uploaded_bytes = uploaded;
        t
    }

    #[test]
    fn goal_reached_only_once_and_cumulative_upload() {
        let g = Goals::in_memory();
        g.set_rules(Rules {
            target: Target {
                ratio: 1.5,
                hours: 0,
            },
            action: "pause".into(),
        })
        .unwrap();
        let yes = |_: &str| true;
        assert!(g.tick(&[item("a", 800)], &yes, 60).0.is_empty());
        // Le moteur a redémarré : son compteur repart de zéro.
        let (done, pause) = g.tick(&[item("a", 700)], &yes, 60);
        assert_eq!(done, [("a".to_owned(), "Film".to_owned())]);
        assert!(pause);
        assert!(g.tick(&[item("a", 900)], &yes, 60).0.is_empty());
        let r = g.report(&[item("a", 900)], &yes);
        assert_eq!(r.items[0].uploaded_bytes, 1700);
        assert_eq!(r.items[0].seeded_secs, 180);
        assert!(r.items[0].reached);
        // Objectif propre (durée) : tout se recompte.
        g.set_override(
            "a",
            Some(Target {
                ratio: 0.0,
                hours: 1,
            }),
        );
        let r = g.report(&[item("a", 900)], &yes);
        assert!(!r.items[0].reached && r.items[0].own_target);
        assert!(g
            .set_rules(Rules {
                target: Target::default(),
                action: "rm".into()
            })
            .is_err());
    }
}
