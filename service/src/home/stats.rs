//! Statistiques personnelles (appli « Statistiques » de l'accueil) :
//! envoyé et reçu par jour, temps passé à partager et partages qui servent
//! le plus. Comptées sur ce PC à chaque tour de l'accueil, d'après les
//! compteurs du moteur ; rien n'est envoyé à personne. Gardées 400 jours
//! dans `statistiques.json`.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use crate::torrent::info::TorrentInfo;

const KEEP_DAYS: u32 = 400;
/// Torrents gardés au plus dans le classement.
const KEEP_TORRENTS: usize = 300;
/// Un tour plus long que ça (PC en veille) ne compte pas en temps de partage.
const MAX_TICK: u64 = 5 * 60;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Day {
    pub up: u64,
    pub down: u64,
    /// Secondes passées avec au moins un fichier complet en partage.
    pub seed_secs: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PerTorrent {
    pub name: String,
    /// Envoyé et reçu, par jour (numéro de jour UTC).
    #[serde(default)]
    pub days: BTreeMap<u32, (u64, u64)>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Data {
    days: BTreeMap<u32, Day>,
    torrents: HashMap<String, PerTorrent>,
}

#[derive(Debug, Serialize)]
pub struct Top {
    pub id: String,
    pub name: String,
    pub up: u64,
    pub down: u64,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// Premier jour couvert (numéro de jour UTC) et nombre de jours.
    pub first_day: u32,
    pub days: Vec<Day>,
    pub up: u64,
    pub down: u64,
    pub seed_secs: u64,
    pub top: Vec<Top>,
    /// Jour où le relevé a commencé sur ce PC.
    pub since_day: Option<u32>,
}

pub struct Stats {
    data: Mutex<Data>,
    /// Derniers compteurs lus (envoyé, reçu) par torrent, depuis le
    /// démarrage du service.
    last: Mutex<HashMap<String, (u64, u64)>>,
    last_tick: Mutex<Option<u64>>,
    file: Option<PathBuf>,
}

pub fn day_of(secs: u64) -> u32 {
    (secs / 86_400) as u32
}

/// Ce qui s'est ajouté à un compteur depuis la dernière lecture. Un
/// compteur qui recule (torrent relancé) repart de zéro.
fn delta(now: u64, before: Option<u64>) -> u64 {
    match before {
        Some(b) if now >= b => now - b,
        Some(_) => now,
        None => 0,
    }
}

impl Stats {
    pub fn open(file: PathBuf) -> Self {
        let data = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            data: Mutex::new(data),
            last: Mutex::default(),
            last_tick: Mutex::default(),
            file: Some(file),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            data: Mutex::default(),
            last: Mutex::default(),
            last_tick: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Tour de l'accueil : ajoute ce qui a été envoyé et reçu depuis.
    pub fn tick(&self, items: &[TorrentInfo], now: u64) {
        let today = day_of(now);
        let elapsed = {
            let mut last = self.last_tick.lock().unwrap_or_else(|e| e.into_inner());
            let e = last.map_or(0, |l| now.saturating_sub(l));
            *last = Some(now);
            if e > MAX_TICK {
                0
            } else {
                e
            }
        };
        let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
        let mut data = self.lock();
        let mut changed = false;
        for i in items {
            let before = last.insert(i.id.clone(), (i.uploaded_bytes, i.downloaded_bytes));
            let up = delta(i.uploaded_bytes, before.map(|b| b.0));
            let down = delta(i.downloaded_bytes, before.map(|b| b.1));
            if up == 0 && down == 0 {
                continue;
            }
            let day = data.days.entry(today).or_default();
            day.up += up;
            day.down += down;
            let t = data.torrents.entry(i.id.clone()).or_default();
            t.name = i.name.chars().take(200).collect();
            let d = t.days.entry(today).or_default();
            d.0 += up;
            d.1 += down;
            changed = true;
        }
        let sharing = items
            .iter()
            .any(|i| i.state == "termine" && i.progress >= 1.0);
        if sharing && elapsed > 0 {
            data.days.entry(today).or_default().seed_secs += elapsed;
            changed = true;
        }
        if changed {
            Self::prune(&mut data, today);
            self.save(&data);
        }
    }

    fn prune(data: &mut Data, today: u32) {
        let oldest = today.saturating_sub(KEEP_DAYS);
        data.days.retain(|d, _| *d >= oldest);
        for t in data.torrents.values_mut() {
            t.days.retain(|d, _| *d >= oldest);
        }
        data.torrents.retain(|_, t| !t.days.is_empty());
        if data.torrents.len() > KEEP_TORRENTS {
            let mut sums: Vec<(String, u64)> = data
                .torrents
                .iter()
                .map(|(k, t)| (k.clone(), t.days.values().map(|d| d.0).sum()))
                .collect();
            sums.sort_by_key(|s| std::cmp::Reverse(s.1));
            for (k, _) in sums.into_iter().skip(KEEP_TORRENTS) {
                data.torrents.remove(&k);
            }
        }
    }

    fn save(&self, data: &Data) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(data) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("statistiques non enregistrées : {e}");
                }
            }
            Err(e) => eprintln!("statistiques non enregistrées : {e}"),
        }
    }

    /// Les `days` derniers jours (0 : tout ce qui est gardé).
    pub fn report(&self, days: u32, now: u64) -> Report {
        let data = self.lock();
        let today = day_of(now);
        let since_day = data.days.keys().next().copied();
        let first = if days == 0 {
            since_day.unwrap_or(today)
        } else {
            today + 1 - days.min(KEEP_DAYS)
        };
        let list: Vec<Day> = (first..=today)
            .map(|d| data.days.get(&d).copied().unwrap_or_default())
            .collect();
        let mut top: Vec<Top> = data
            .torrents
            .iter()
            .map(|(id, t)| {
                let (up, down) = t
                    .days
                    .range(first..)
                    .fold((0, 0), |acc, (_, d)| (acc.0 + d.0, acc.1 + d.1));
                Top {
                    id: id.clone(),
                    name: t.name.clone(),
                    up,
                    down,
                }
            })
            .filter(|t| t.up > 0)
            .collect();
        top.sort_by_key(|t| std::cmp::Reverse(t.up));
        top.truncate(8);
        Report {
            first_day: first,
            up: list.iter().map(|d| d.up).sum(),
            down: list.iter().map(|d| d.down).sum(),
            seed_secs: list.iter().map(|d| d.seed_secs).sum(),
            days: list,
            top,
            since_day,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, up: u64, down: u64, state: &'static str) -> TorrentInfo {
        let mut t = crate::torrent::info::pending(id, "Film", None, std::time::Duration::ZERO);
        t.uploaded_bytes = up;
        t.downloaded_bytes = down;
        t.state = state;
        t.progress = if state == "termine" { 1.0 } else { 0.5 };
        t
    }

    #[test]
    fn compte_les_ecarts_et_les_redemarrages() {
        let s = Stats::in_memory();
        let day = 20_000 * 86_400;
        // Première lecture : point de départ, rien n'est compté.
        s.tick(&[item("a", 500, 900, "termine")], day);
        s.tick(&[item("a", 800, 1000, "termine")], day + 60);
        // Torrent relancé : le compteur d'envoi repart de zéro.
        s.tick(&[item("a", 100, 1000, "termine")], day + 120);
        let r = s.report(7, day + 130);
        assert_eq!(r.days.len(), 7);
        assert_eq!(r.up, 400);
        assert_eq!(r.down, 100);
        assert_eq!(r.seed_secs, 120);
        assert_eq!(r.top[0].id, "a");
        assert_eq!(r.top[0].up, 400);
    }

    #[test]
    fn une_veille_ne_compte_pas() {
        let s = Stats::in_memory();
        s.tick(&[item("a", 0, 0, "termine")], 1_000_000);
        s.tick(&[item("a", 10, 0, "termine")], 1_000_000 + 3_600);
        assert_eq!(s.report(1, 1_003_600).seed_secs, 0);
    }
}
