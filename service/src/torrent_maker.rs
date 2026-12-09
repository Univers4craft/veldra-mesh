//! Outil « Créer un torrent » du bureau : fabrique le .torrent d'un fichier
//! ou d'un dossier choisi par l'utilisateur, en tâche de fond, et le range
//! dans `<téléchargements>/Torrents créés`. Une seule création à la fois.
//! Le contenu reste sous la responsabilité de l'utilisateur.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::maketorrent::{create, Progress};

#[derive(Clone, Serialize)]
pub struct Done {
    pub name: String,
    pub file: String,
    pub folder: String,
    pub hash: String,
    pub size: u64,
    pub magnet: String,
}

#[derive(Serialize)]
pub struct Status {
    pub running: bool,
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub result: Option<Done>,
    pub error: Option<String>,
}

#[derive(Default)]
struct Job {
    running: bool,
    progress: Arc<Progress>,
    result: Option<Result<Done, String>>,
}

#[derive(Default)]
pub struct Maker {
    job: Arc<Mutex<Job>>,
}

impl Maker {
    pub fn status(&self) -> Status {
        let job = self.job.lock().unwrap_or_else(|e| e.into_inner());
        let (done, total) = job.progress.get();
        Status {
            running: job.running,
            done_bytes: done,
            total_bytes: total,
            result: job.result.clone().and_then(Result::ok),
            error: job.result.clone().and_then(Result::err),
        }
    }

    /// Lance la création ; refuse si une autre tourne déjà.
    pub fn start(
        &self,
        rt: &tokio::runtime::Handle,
        path: PathBuf,
        trackers: Vec<String>,
        out_dir: PathBuf,
    ) -> Result<(), String> {
        if !path.is_absolute() || !path.exists() {
            return Err("Ce fichier ou ce dossier n'existe pas.".into());
        }
        let trackers: Vec<String> = trackers
            .into_iter()
            .map(|t| t.trim().to_owned())
            .filter(|t| is_tracker(t))
            .take(20)
            .collect();
        let progress = {
            let mut job = self.job.lock().map_err(|_| "outil indisponible")?;
            if job.running {
                return Err("Une création est déjà en cours.".into());
            }
            *job = Job {
                running: true,
                ..Job::default()
            };
            Arc::clone(&job.progress)
        };
        let job = Arc::clone(&self.job);
        rt.spawn_blocking(move || {
            let result = make(&path, &trackers, &out_dir, &progress);
            let mut job = job.lock().unwrap_or_else(|e| e.into_inner());
            job.running = false;
            job.result = Some(result);
        });
        Ok(())
    }
}

fn make(
    path: &Path,
    trackers: &[String],
    out_dir: &Path,
    progress: &Progress,
) -> Result<Done, String> {
    let created = create(path, progress).map_err(|e| format!("Création impossible : {e}"))?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "torrent".into());
    std::fs::create_dir_all(out_dir)
        .map_err(|_| "Dossier « Torrents créés » impossible à créer.")?;
    let file = free_name(out_dir, &safe_file_name(&name));
    std::fs::write(&file, &created.torrent).map_err(|_| "Impossible d'enregistrer le .torrent.")?;
    let hash = hex::encode(created.info_hash);
    Ok(Done {
        magnet: crate::import::magnet(&hash, &name, trackers, None),
        name,
        file: file.to_string_lossy().into_owned(),
        folder: out_dir.to_string_lossy().into_owned(),
        hash,
        size: created.total_bytes,
    })
}

fn is_tracker(url: &str) -> bool {
    url.len() <= 300
        && ["udp://", "http://", "https://", "wss://"]
            .iter()
            .any(|p| url.starts_with(p))
        && !url.chars().any(char::is_whitespace)
}

/// Nom de fichier sans caractère interdit sous Windows ni Linux.
fn safe_file_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .take(150)
        .collect();
    let clean = clean.trim_matches(['.', ' ']).to_owned();
    if clean.is_empty() {
        "torrent".into()
    } else {
        clean
    }
}

/// `nom.torrent`, ou `nom (2).torrent` s'il existe déjà.
fn free_name(dir: &Path, base: &str) -> PathBuf {
    let first = dir.join(format!("{base}.torrent"));
    if !first.exists() {
        return first;
    }
    (2..1000)
        .map(|n| dir.join(format!("{base} ({n}).torrent")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cree_et_range_le_torrent() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path().join(if cfg!(windows) {
            "Mon film_ libre"
        } else {
            "Mon film: libre"
        });
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("a.txt"), b"bonjour").unwrap();
        let out = dir.path().join("sortie");
        let done = make(
            &data,
            &["udp://tracker.exemple:80".into()],
            &out,
            &Progress::default(),
        )
        .unwrap();
        assert!(done.file.ends_with("Mon film_ libre.torrent"));
        assert!(done.magnet.contains(&done.hash));
        assert_eq!(done.size, 7);
        let again = make(&data, &[], &out, &Progress::default()).unwrap();
        assert!(again.file.ends_with("Mon film_ libre (2).torrent"));
    }

    #[test]
    fn trackers_valides_seulement() {
        assert!(is_tracker("udp://tracker.opentrackr.org:1337/announce"));
        assert!(!is_tracker("javascript:alert(1)"));
        assert!(!is_tracker("http://a b"));
    }
}
