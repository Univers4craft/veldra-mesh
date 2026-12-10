//! Log of the graphical client (`journal-veldra.txt` in the data
//! folder): startup, tray icon, shutdown and crashes. On
//! Windows, without a console, it is the only trace when the window or the icon
//! does not open. Nothing personal is written in it.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

/// Beyond that, the log starts again from zero (the old one is kept as `.1`).
const MAX_BYTES: u64 = 512 * 1024;

fn file() -> PathBuf {
    veldra_core::paths::data_dir().join("journal-veldra.txt")
}

/// Adds a timestamped line (seconds since 1970) with the process number.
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

/// Crashes also go to the log.
pub fn catch_panics() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        write(&format!("plantage : {info}"));
        previous(info);
    }));
}
