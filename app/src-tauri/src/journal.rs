//! Journal du client graphique (`journal-veldra.txt` dans le dossier de
//! données) : démarrage, icône de la barre, fermeture et plantages. Sous
//! Windows, sans console, c'est la seule trace quand la fenêtre ou l'icône
//! ne s'ouvre pas. Rien de personnel n'y est écrit.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Au-delà, le journal repart de zéro (l'ancien est gardé en `.1`).
const MAX_BYTES: u64 = 512 * 1024;

fn file() -> PathBuf {
    veldra_core::paths::data_dir().join("journal-veldra.txt")
}

/// Ajoute une ligne horodatée (secondes depuis 1970) avec le numéro du processus.
pub fn write(message: &str) {
    let path = file();
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES) {
        let _ = std::fs::rename(&path, path.with_extension("txt.1"));
    }
    let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) else {
        return;
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = writeln!(f, "{now} [{}] {message}", std::process::id());
}

/// Les plantages vont aussi au journal.
pub fn catch_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("plantage : {info}"));
        previous(info);
    }));
}
