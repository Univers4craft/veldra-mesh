//! Mise à jour en attente : une nouvelle version a été installée à côté de
//! la fenêtre (de pair à pair, ou par l'outil de développement), mais la
//! fenêtre tourne encore sur l'ancienne. L'interface demande alors s'il faut
//! redémarrer ; à la fermeture, la nouvelle version est prête pour la
//! prochaine ouverture et le service est relancé dessus.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::time::SystemTime;

use serde_json::{json, Value};
use veldra_core::release;

use crate::commands::{blocking, CommandResult};

/// Dernière lecture de `veldrad build-id`, avec la taille et la date du
/// fichier lu : tant qu'il n'a pas changé, inutile de relancer `veldrad`.
static LAST_READ: Mutex<Option<(u64, SystemTime, Option<u64>)>> = Mutex::new(None);

/// Numéro de la version installée sur le disque (`veldrad build-id`).
///
/// L'interface pose la question toutes les minutes : `veldrad` n'est relancé
/// que si son fichier a changé (nouvelle version installée).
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

/// Vrai si une version plus récente que celle de la fenêtre est installée.
pub fn pending() -> bool {
    let current = release::current_build();
    current > 0 && installed_build().is_some_and(|b| b > current)
}

/// Exécutable de l'application installée (le chemin de la fenêtre en cours
/// peut désigner l'ancien fichier, déjà remplacé).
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

/// Ferme la fenêtre et rouvre la nouvelle version.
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

/// Nouvelle fenêtre lancée par `update_restart`. L'ancienne tient encore
/// son port un instant : sans `VELDRA_RELANCE`, la nouvelle la croirait
/// toujours ouverte et s'arrêterait aussitôt, et plus rien ne tournerait
/// (ni fenêtre, ni icône de la barre) après la mise à jour.
fn relaunch_command(exe: PathBuf) -> std::process::Command {
    let mut command = veldra_core::process::command(exe);
    command
        .env(crate::instance::RESTARTING, "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Le service se relance seul après une mise à jour ; s'il tourne encore sur
/// une version plus ancienne que celle installée, on le relance ici.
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
    fn la_nouvelle_fenetre_ne_cede_pas_a_l_ancienne() {
        let command = relaunch_command(PathBuf::from("veldra"));
        let relance = command
            .get_envs()
            .find(|(k, _)| *k == crate::instance::RESTARTING)
            .and_then(|(_, v)| v);
        assert_eq!(relance, Some(std::ffi::OsStr::new("1")));
    }
}
