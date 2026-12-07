//! Vidéos rendues lisibles : quand le lecteur intégré ou la télé ne sait
//! pas lire un fichier (MKV, AVI, HEVC, son DTS…), Veldra en prépare une
//! copie MP4 (H.264 + AAC) avec FFmpeg, gardée dans un cache. Le fichier
//! téléchargé n'est jamais modifié.

pub mod convert;
pub mod install;
pub mod probe;

#[cfg(test)]
mod essai;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use serde_json::json;
use tiny_http::{Method, Request};

use crate::api::Reply;
use crate::torrent::Engine;
use probe::Plan;

/// Copies gardées au plus (les plus anciennes partent).
const KEEP: usize = 4;

#[derive(Debug, Clone, Default)]
struct Job {
    running: bool,
    progress: f64,
    plan: Option<Plan>,
    error: Option<String>,
}

static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);

fn with_jobs<R>(f: impl FnOnce(&mut HashMap<String, Job>) -> R) -> R {
    let mut g = JOBS.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(HashMap::new))
}

fn cache_dir() -> PathBuf {
    veldra_core::paths::data_dir().join("lecture-compatible")
}

fn key(id: &str, index: usize, lang: &str) -> String {
    format!("{}-{index}-{lang}", id.to_ascii_lowercase())
}

/// Langue du son : deux lettres minuscules, sinon aucune préférence.
pub fn clean_lang(lang: &str) -> &str {
    if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) {
        lang
    } else {
        "xx"
    }
}

/// Copie lisible déjà prête.
pub fn ready(id: &str, index: usize, lang: &str) -> Option<PathBuf> {
    // L'empreinte vient de l'adresse demandée : jamais de « ..\ » (Windows)
    // ni d'autre caractère qui sortirait du dossier des copies.
    if !(id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())) {
        return None;
    }
    let path = cache_dir().join(format!("{}.mp4", key(id, index, clean_lang(lang))));
    path.exists().then_some(path)
}

#[derive(Debug, Serialize)]
pub struct Status {
    /// « direct », « pret », « en_cours », « a_faire », « pas_fini »,
    /// « sans_ffmpeg » ou « erreur ».
    pub state: &'static str,
    pub plan: Option<Plan>,
    pub progress: f64,
    pub error: Option<String>,
    pub install: install::Install,
}

pub fn status(engine: &Engine, id: &str, index: usize, lang: &str) -> anyhow::Result<Status> {
    let lang = clean_lang(lang);
    let k = key(id, index, lang);
    let job = with_jobs(|j| j.get(&k).cloned()).unwrap_or_default();
    let mut s = Status {
        state: "a_faire",
        plan: job.plan,
        progress: job.progress,
        error: job.error.clone(),
        install: install::state(),
    };
    if ready(id, index, lang).is_some() {
        s.state = "pret";
        return Ok(s);
    }
    if job.running {
        s.state = "en_cours";
        return Ok(s);
    }
    if job.error.is_some() {
        s.state = "erreur";
        return Ok(s);
    }
    let (path, complete) = engine.file_on_disk(id, index)?;
    if !complete {
        s.state = "pas_fini";
        return Ok(s);
    }
    if install::tool("ffprobe").is_none() || install::tool("ffmpeg").is_none() {
        s.state = "sans_ffmpeg";
        return Ok(s);
    }
    let plan = match job.plan {
        Some(p) => p,
        None => {
            let p = probe::probe(&path, lang)?.plan;
            with_jobs(|j| j.entry(k).or_default().plan = Some(p));
            p
        }
    };
    s.plan = Some(plan);
    if plan == Plan::Direct {
        s.state = "direct";
    }
    Ok(s)
}

/// Lance la préparation de la copie lisible (en tâche de fond).
pub fn start(engine: &Engine, id: &str, index: usize, lang: &str) -> anyhow::Result<()> {
    let lang = clean_lang(lang).to_owned();
    let k = key(id, index, &lang);
    if ready(id, index, &lang).is_some() {
        return Ok(());
    }
    let (input, complete) = engine.file_on_disk(id, index)?;
    anyhow::ensure!(complete, "Le fichier n'est pas encore entièrement reçu.");
    let fresh = with_jobs(|j| {
        let job = j.entry(k.clone()).or_default();
        if job.running {
            return false;
        }
        *job = Job {
            running: true,
            plan: job.plan,
            ..Job::default()
        };
        true
    });
    if !fresh {
        return Ok(());
    }
    std::thread::Builder::new()
        .name("conversion".into())
        .spawn(move || {
            let result = (|| {
                let probed = probe::probe(&input, &lang)?;
                with_jobs(|j| j.entry(k.clone()).or_default().plan = Some(probed.plan));
                let dir = cache_dir();
                std::fs::create_dir_all(&dir)?;
                trim(&dir);
                let part = dir.join(format!("{k}.part.mp4"));
                let done = dir.join(format!("{k}.mp4"));
                let r = convert::run(&probed, &input, &part, |p| {
                    with_jobs(|j| j.entry(k.clone()).or_default().progress = p);
                });
                if r.is_err() {
                    let _ = std::fs::remove_file(&part);
                }
                r?;
                std::fs::rename(&part, &done)?;
                anyhow::Ok(())
            })();
            with_jobs(|j| {
                let job = j.entry(k).or_default();
                job.running = false;
                job.error = result.err().map(|e| e.to_string());
            });
        })?;
    Ok(())
}

/// Garde les `KEEP - 1` copies les plus récentes avant d'en faire une.
fn trim(dir: &std::path::Path) {
    let mut files: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let extra = files.len().saturating_sub(KEEP - 1);
    for (_, path) in files.into_iter().take(extra) {
        let _ = std::fs::remove_file(path);
    }
}

/// `/v1/lisible/<empreinte>/<n>?langue=fr` (état, POST pour lancer) et
/// `/v1/ffmpeg` (état, POST pour installer).
pub fn route(engine: &Engine, rt: &tokio::runtime::Handle, request: &mut Request) -> Option<Reply> {
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let lang = query
        .split('&')
        .find_map(|p| p.strip_prefix("langue="))
        .unwrap_or("xx");
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let bad = |e: anyhow::Error| (400, e.to_string());
    let reply = match (request.method(), parts.as_slice()) {
        (Method::Get, ["v1", "ffmpeg"]) => Ok(json!({
            "found": install::tool("ffmpeg").is_some() && install::tool("ffprobe").is_some(),
            "install": install::state(),
        })),
        (Method::Post, ["v1", "ffmpeg"]) => {
            install::start(rt);
            Ok(json!({ "install": install::state() }))
        }
        (method, ["v1", "lisible", id, n]) => {
            let Ok(index) = n.parse::<usize>() else {
                return Some(Err((400, "Fichier invalide.".into())));
            };
            if *method == Method::Post {
                if let Err(e) = start(engine, id, index, lang) {
                    return Some(Err(bad(e)));
                }
            }
            status(engine, id, index, lang)
                .map_err(bad)
                .and_then(|s| serde_json::to_value(s).map_err(|e| (500, e.to_string())))
        }
        _ => return None,
    };
    Some(reply)
}
