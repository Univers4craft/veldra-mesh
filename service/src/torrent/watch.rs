//! Ce que le service sait de chaque téléchargement en plus du moteur :
//! mises en attente décidées par le superviseur (file, disque), suivi des
//! pairs et des données vérifiées, tentatives de reprise après erreur.
//!
//! Les mises en attente sont enregistrées sur le disque : après un
//! redémarrage, un téléchargement mis de côté faute de place reprend tout
//! seul quand la place revient, au lieu de rester en pause.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use super::webseed::Job;

/// Pourquoi le superviseur a mis un téléchargement de côté.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Hold {
    /// Trop de téléchargements en même temps : il attend son tour.
    File,
    /// Pas assez de place sur le disque de destination.
    #[serde(rename = "disque")]
    Disk,
    /// Mis de côté dans le moteur pendant qu'il se télécharge depuis ses
    /// sources web (voir `webseed`). Après un redémarrage, il est relancé.
    Web,
}

impl Hold {
    pub fn state(self) -> &'static str {
        match self {
            Hold::File => "file",
            Hold::Disk => "disque",
            Hold::Web => "actif",
        }
    }
}

/// Suivi d'un téléchargement actif.
#[derive(Debug, Clone)]
pub struct Track {
    /// Début de la session active (ajout, reprise ou redémarrage).
    pub since: Instant,
    /// Octets reçus et vérifiés depuis `since`, au dernier relevé.
    pub checked: u64,
    /// Dernière fois que des données vérifiées sont arrivées.
    pub verified_at: Option<Instant>,
}

impl Track {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            checked: 0,
            verified_at: None,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Retry {
    pub attempts: u32,
    pub next_at: Instant,
}

#[derive(Debug, Default)]
pub struct Watch {
    pub holds: BTreeMap<String, Hold>,
    /// Octets qui manquent sur le disque, pour les mises en attente « disque ».
    pub missing: HashMap<String, u64>,
    pub tracks: HashMap<String, Track>,
    pub retries: HashMap<String, Retry>,
    /// Repris à la main alors qu'ils attendaient leur tour : jamais remis en file.
    pub forced: HashSet<String>,
    /// Téléchargements en cours depuis leurs sources web.
    pub web: HashMap<String, Arc<Job>>,
    /// Morceaux modifiés sur le site d'origine depuis la création du torrent.
    pub web_stale: HashMap<String, u32>,
    /// Prochain essai des sources web permis.
    pub web_retry: HashMap<String, Instant>,
    /// Torrents sans source web : inutile de relire leur .torrent.
    pub no_web: HashSet<String>,
    file: Option<PathBuf>,
}

impl Watch {
    /// Relit les mises en attente enregistrées dans `file`.
    pub fn load(file: PathBuf) -> Self {
        let holds = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            holds,
            file: Some(file),
            ..Self::default()
        }
    }

    pub fn hold(&mut self, hash: &str, why: Hold) -> bool {
        let changed = self.holds.insert(hash.to_owned(), why) != Some(why);
        if changed {
            self.save();
        }
        changed
    }

    pub fn release(&mut self, hash: &str) -> Option<Hold> {
        self.missing.remove(hash);
        let was = self.holds.remove(hash);
        if was.is_some() {
            self.save();
        }
        was
    }

    /// Oublie tout d'un téléchargement retiré.
    pub fn forget(&mut self, hash: &str) {
        self.release(hash);
        self.tracks.remove(hash);
        self.retries.remove(hash);
        self.forced.remove(hash);
        self.stop_web(hash);
        self.web_stale.remove(hash);
        self.web_retry.remove(hash);
        self.no_web.remove(hash);
    }

    /// Arrête un téléchargement web en cours (pause ou retrait voulus).
    pub fn stop_web(&mut self, hash: &str) {
        if let Some(job) = self.web.remove(hash) {
            job.cancel();
        }
    }

    fn save(&self) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(&self.holds) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("mises en attente non enregistrées : {e}");
                }
            }
            Err(e) => eprintln!("mises en attente non enregistrées : {e}"),
        }
    }
}

pub fn holds_file(torrents_dir: &Path) -> PathBuf {
    torrents_dir.join("veldra-attente.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queued_items_survive_the_restart() {
        let dir = std::env::temp_dir().join(format!("veldra-watch-{}", std::process::id()));
        let file = holds_file(&dir);
        let mut w = Watch::load(file.clone());
        assert!(w.hold("aa", Hold::Disk));
        assert!(!w.hold("aa", Hold::Disk));
        w.hold("bb", Hold::File);
        w.release("bb");
        let again = Watch::load(file);
        assert_eq!(again.holds.get("aa"), Some(&Hold::Disk));
        assert!(!again.holds.contains_key("bb"));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn unreadable_file_ignored() {
        let dir = std::env::temp_dir().join(format!("veldra-watch2-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = holds_file(&dir);
        std::fs::write(&file, b"{pas du json").unwrap();
        assert!(Watch::load(file).holds.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }
}
