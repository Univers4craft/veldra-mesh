//! Réglages > Compte > Sauvegarde du profil : exporter le compte, les
//! réglages, les sources et les secrets dans un fichier `.veldra` chiffré,
//! puis le restaurer sur un autre PC (aussi depuis l'écran de connexion).
//! Les règles et le chiffrement vivent dans `veldra_core::backup`.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use veldra_core::backup::{self, Contents};
use veldra_core::interface::InterfacePrefs;
use veldra_core::secrets::SecretStore;
use veldra_core::settings::Settings;
use veldra_core::{fsutil, paths};

use crate::commands::{blocking, message, CommandResult, LOCKED};
use crate::proxy::service;
use crate::state::AppState;

/// Configuration de la seedbox, gardée par le service à côté des réglages.
const SEEDBOX_FILE: &str = "seedbox.json";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Réglages actuels : ceux du service, ou le fichier s'il est arrêté.
async fn current_settings() -> Settings {
    match service("GET", "/v1/settings".into(), None).await {
        Ok(v) => serde_json::from_value(v).unwrap_or_else(|_| Settings::load()),
        Err(_) => Settings::load(),
    }
}

/// Exporte la sauvegarde. Renvoie le chemin du fichier, ou rien si
/// l'utilisateur a fermé la fenêtre d'enregistrement.
#[tauri::command]
pub async fn backup_export(
    account_password: String,
    backup_password: String,
    display: BTreeMap<String, String>,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Option<String>> {
    backup::check_password(&backup_password).map_err(text)?;
    let (key, pseudo) = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        let s = guard.as_ref().ok_or("Vous n'êtes pas connecté.")?;
        (s.identity.public_key_hex(), s.pseudo.clone())
    };
    let settings = current_settings().await;
    let (store, secrets) = (Arc::clone(&state.store), Arc::clone(&state.secrets));
    blocking(move || {
        // Le mot de passe du compte confirme que c'est bien son titulaire.
        let profile = store.export(&key, &account_password).map_err(message)?;
        let contents = Contents {
            created_at: now(),
            profile: Some(profile),
            settings: Some(settings),
            interface: Some(InterfacePrefs::load(&paths::interface_file())),
            seedbox: std::fs::read(paths::data_dir().join(SEEDBOX_FILE))
                .ok()
                .and_then(|raw| serde_json::from_slice(&raw).ok()),
            secrets: read_secrets(secrets.as_ref()),
            display,
        }
        .sanitized();
        let sealed = backup::seal(&contents, &backup_password, Default::default()).map_err(text)?;

        let name = format!("veldra-mesh-{}.{}", safe_name(&pseudo), backup::EXTENSION);
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(name)
            .add_filter("Veldra Mesh", &[backup::EXTENSION])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        let target = with_extension(target);
        fsutil::write_private(&target, &sealed)
            .map_err(|_| "Impossible d'écrire le fichier de sauvegarde.".to_owned())?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

fn read_secrets(store: &dyn SecretStore) -> BTreeMap<String, String> {
    backup::secret_entries()
        .into_iter()
        .filter_map(|k| store.get(&k).ok().flatten().map(|v| (k, v)))
        .collect()
}

fn safe_name(pseudo: &str) -> String {
    pseudo
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect()
}

fn with_extension(path: PathBuf) -> PathBuf {
    if path.extension().is_some_and(|e| e == backup::EXTENSION) {
        path
    } else {
        let mut name = path.into_os_string();
        name.push(".");
        name.push(backup::EXTENSION);
        name.into()
    }
}

/// Choisit le fichier de sauvegarde à restaurer.
#[tauri::command]
pub async fn backup_pick(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .add_filter("Veldra Mesh", &[backup::EXTENSION])
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

/// Parties de la sauvegarde à remettre en place.
#[derive(Deserialize)]
pub struct Parts {
    account: bool,
    settings: bool,
    secrets: bool,
    display: bool,
}

#[derive(Serialize)]
pub struct Restored {
    /// Pseudo du compte remis sur ce PC (à utiliser pour se connecter).
    pseudo: Option<String>,
    settings: bool,
    secrets: usize,
    /// Préférences d'affichage, que l'interface remet elle-même.
    display: BTreeMap<String, String>,
}

#[tauri::command]
pub async fn backup_restore(
    path: String,
    password: String,
    parts: Parts,
    state: State<'_, AppState>,
) -> CommandResult<Restored> {
    let (store, secrets) = (Arc::clone(&state.store), Arc::clone(&state.secrets));
    let contents =
        blocking(move || backup::read(&PathBuf::from(path), &password).map_err(text)).await?;
    let contents = Arc::new(contents);

    // Le compte d'abord : un pseudo déjà pris ici arrête tout, sans rien changer.
    let pseudo = if parts.account {
        let c = Arc::clone(&contents);
        blocking(move || match &c.profile {
            Some(profile) => Ok(Some(store.import(profile).map_err(message)?.pseudo)),
            None => Ok(None),
        })
        .await?
    } else {
        None
    };

    let mut restored_settings = false;
    if parts.settings {
        if let Some(imported) = contents.settings.clone() {
            let settings = backup::adapt_settings(imported, &current_settings().await);
            let value = serde_json::to_value(&settings).map_err(text)?;
            if service("PUT", "/v1/settings".into(), Some(value))
                .await
                .is_err()
            {
                settings
                    .save()
                    .map_err(|_| "Impossible d'enregistrer les réglages.".to_owned())?;
            }
            restored_settings = true;
        }
    }

    let c = Arc::clone(&contents);
    let (with_settings, with_secrets) = (parts.settings, parts.secrets);
    let secrets_count = blocking(move || {
        if with_settings {
            if let Some(prefs) = &c.interface {
                let _ = prefs.save(&paths::interface_file());
            }
            if let Some(seedbox) = &c.seedbox {
                let raw = serde_json::to_vec_pretty(seedbox).map_err(text)?;
                fsutil::write_private(&paths::data_dir().join(SEEDBOX_FILE), &raw).map_err(text)?;
            }
        }
        let mut count = 0;
        if with_secrets {
            for (key, value) in &c.secrets {
                secrets.set(key, value).map_err(text)?;
                count += 1;
            }
        }
        Ok(count)
    })
    .await?;

    Ok(Restored {
        pseudo,
        settings: restored_settings,
        secrets: secrets_count,
        display: if parts.display {
            contents.display.clone()
        } else {
            BTreeMap::new()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_file_name() {
        assert_eq!(safe_name("a/b..c"), "a-b--c");
        assert_eq!(
            with_extension(PathBuf::from("/tmp/x")),
            PathBuf::from("/tmp/x.veldra")
        );
        assert_eq!(
            with_extension(PathBuf::from("/tmp/x.veldra")),
            PathBuf::from("/tmp/x.veldra")
        );
    }
}
