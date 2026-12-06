//! Où trouver FFmpeg, et son installation en un clic s'il manque.
//!
//! On prend d'abord la copie installée par Veldra (dossier de données),
//! sinon celle du système. L'installation télécharge la version officielle
//! « GPL » de FFmpeg-Builds (GitHub BtbN), vérifie son empreinte SHA-256
//! publiée avec elle, puis l'extrait avec `tar` (présent sous Linux et
//! Windows 10+). FFmpeg est un programme séparé, lancé seulement pour
//! convertir : rien n'est lié au code de Veldra.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::Serialize;
use sha2::{Digest, Sha256};

const RELEASE: &str = "https://github.com/BtbN/FFmpeg-Builds/releases/download/latest";
#[cfg(windows)]
const ARCHIVE: &str = "ffmpeg-master-latest-win64-gpl.zip";
#[cfg(not(windows))]
const ARCHIVE: &str = "ffmpeg-master-latest-linux64-gpl.tar.xz";
const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// État de l'installation, pour la barre de progression.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Install {
    pub running: bool,
    pub received: u64,
    pub total: u64,
    pub error: Option<String>,
}

static STATE: Mutex<Install> = Mutex::new(Install {
    running: false,
    received: 0,
    total: 0,
    error: None,
});

pub fn state() -> Install {
    STATE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn dir() -> PathBuf {
    veldra_core::paths::data_dir().join("ffmpeg")
}

fn works(program: &Path) -> bool {
    let mut cmd = veldra_core::process::command(program);
    cmd.arg("-version");
    cmd.output().is_ok_and(|o| o.status.success())
}

/// Outils déjà trouvés (seuls les succès sont retenus).
static FOUND: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

/// Chemin d'un outil FFmpeg (`ffmpeg` ou `ffprobe`) qui fonctionne.
pub fn tool(name: &str) -> Option<PathBuf> {
    if let Some((_, p)) = FOUND
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(n, _)| n == name)
    {
        return Some(p.clone());
    }
    let own = dir().join(format!("{name}{EXE}"));
    let found = if own.exists() && works(&own) {
        Some(own)
    } else {
        let system = PathBuf::from(name);
        works(&system).then_some(system)
    }?;
    FOUND
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((name.to_owned(), found.clone()));
    Some(found)
}

/// Lance l'installation en tâche de fond (une seule à la fois).
pub fn start(rt: &tokio::runtime::Handle) {
    {
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if s.running {
            return;
        }
        *s = Install {
            running: true,
            ..Install::default()
        };
    }
    rt.spawn(async {
        let result = install().await;
        let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
        s.running = false;
        s.error = result.err().map(|e| format!("{e:#}"));
    });
}

async fn install() -> anyhow::Result<()> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let sums = client
        .get(format!("{RELEASE}/checksums.sha256"))
        .send()
        .await?
        .error_for_status()?
        .text()
        .await?;
    let expected = sums
        .lines()
        .find(|l| l.split_whitespace().nth(1) == Some(ARCHIVE))
        .and_then(|l| l.split_whitespace().next())
        .ok_or_else(|| anyhow::anyhow!("Empreinte de FFmpeg introuvable."))?
        .to_ascii_lowercase();

    let mut response = client
        .get(format!("{RELEASE}/{ARCHIVE}"))
        .send()
        .await?
        .error_for_status()?;
    STATE.lock().unwrap_or_else(|e| e.into_inner()).total = response.content_length().unwrap_or(0);
    let work = dir().with_extension("installation");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work)?;
    let archive = work.join(ARCHIVE);
    let mut file = std::fs::File::create(&archive)?;
    let mut hash = Sha256::new();
    while let Some(chunk) = response.chunk().await? {
        use std::io::Write;
        hash.update(&chunk);
        file.write_all(&chunk)?;
        STATE.lock().unwrap_or_else(|e| e.into_inner()).received += chunk.len() as u64;
    }
    drop(file);
    anyhow::ensure!(
        hex::encode(hash.finalize()) == expected,
        "Le fichier téléchargé est abîmé (empreinte différente). Réessayez."
    );

    let mut tar = veldra_core::process::command("tar");
    tar.arg("-xf").arg(&archive).arg("-C").arg(&work);
    anyhow::ensure!(
        tar.status()?.success(),
        "Impossible d'extraire FFmpeg (outil « tar » absent ?)."
    );
    FOUND.lock().unwrap_or_else(|e| e.into_inner()).clear();
    let target = dir();
    let _ = std::fs::remove_dir_all(&target);
    std::fs::create_dir_all(&target)?;
    for name in ["ffmpeg", "ffprobe"] {
        let file = format!("{name}{EXE}");
        let found = walkdir::WalkDir::new(&work)
            .into_iter()
            .filter_map(Result::ok)
            .find(|e| e.file_name() == file.as_str())
            .ok_or_else(|| anyhow::anyhow!("{file} absent de l'archive."))?;
        std::fs::rename(found.path(), target.join(&file))?;
    }
    let _ = std::fs::remove_dir_all(&work);
    anyhow::ensure!(
        tool("ffmpeg").is_some(),
        "FFmpeg installé mais ne démarre pas sur ce PC."
    );
    Ok(())
}
