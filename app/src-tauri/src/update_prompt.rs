//! Pending update: a new version has been installed next to
//! the window (peer to peer, or by the development tool), but the
//! window still runs on the old one. The interface then asks whether to
//! restart; on closing, the new version is ready for the
//! next opening and the service is restarted on it.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{json, Value};
use veldra_core::release;

use crate::commands::{blocking, CommandResult};

/// Last read of `veldrad build-id`, with the size and date of the
/// file read: as long as it has not changed, no need to run `veldrad` again.
static LAST_READ: Mutex<Option<(u64, SystemTime, Option<u64>)>> = Mutex::new(None);

/// Number of the version installed on disk (`veldrad build-id`).
///
/// The interface asks every minute: `veldrad` is only run again
/// if its file has changed (new version installed).
fn installed_build() -> Option<u64> {
    let exe = crate::service::service_exe()?;
    let meta = std::fs::metadata(&exe).ok()?;
    let key = (meta.len(), meta.modified().ok()?);
    let mut last = LAST_READ.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((len, modified, build)) = *last {
        if (len, modified) == key {
            return build;
        }
    }
    let build = read_build(&exe);
    *last = Some((key.0, key.1, build));
    build
}

fn read_build(exe: &std::path::Path) -> Option<u64> {
    let out = veldra_core::process::command(exe)
        .arg("build-id")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    String::from_utf8_lossy(&out.stdout).trim().parse().ok()
}

/// True if a version more recent than the window's is installed.
pub fn pending() -> bool {
    let current = release::current_build();
    current > 0 && installed_build().is_some_and(|b| b > current)
}

/// Executable of the installed application (the path of the current window
/// may point to the old file, already replaced).
pub(crate) fn installed_app() -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let name = if cfg!(windows) {
        "veldra.exe"
    } else {
        "veldra"
    };
    let path = dir.join(name);
    path.exists().then_some(path)
}

#[tauri::command]
pub async fn update_pending() -> CommandResult<Value> {
    blocking(|| {
        Ok(json!({
            "pending": pending(),
            "current": release::current_build(),
            "installed": installed_build(),
        }))
    })
    .await
}

/// Closes the window and reopens the new version.
#[tauri::command]
pub fn update_restart(app: tauri::AppHandle) -> CommandResult<()> {
    let exe = installed_app().ok_or("Nouvelle version introuvable.")?;
    restart_service_if_old();
    relaunch_command(exe)
        .spawn()
        .map_err(|e| format!("Redémarrage impossible : {e}"))?;
    app.exit(0);
    Ok(())
}

/// New window launched by `update_restart`. The old one still holds
/// its port for a moment: without `VELDRA_RELANCE`, the new one would think it
/// still open and would stop right away, and nothing would be running
/// (neither window nor tray icon) after the update.
fn relaunch_command(exe: PathBuf) -> std::process::Command {
    let mut command = veldra_core::process::command(exe);
    command
        .env(crate::instance::RESTARTING, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// The service restarts by itself after an update; if it still runs on
/// a version older than the installed one, it is restarted here.
pub fn restart_service_if_old() {
    let Some(installed) = installed_build() else {
        return;
    };
    let running = veldra_core::local_api::fetch_status()
        .ok()
        .map(|s| s.build)
        .unwrap_or(0);
    if running > 0 && running < installed {
        if let Ok(mut child) = crate::service::spawn("install") {
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_window_does_not_yield_to_old_one() {
        let command = relaunch_command(PathBuf::from("veldra"));
        let relaunch = command
            .get_envs()
            .find(|(k, _)| *k == crate::instance::RESTARTING)
            .and_then(|(_, v)| v);
        assert_eq!(relaunch, Some(std::ffi::OsStr::new("1")));
    }
}
