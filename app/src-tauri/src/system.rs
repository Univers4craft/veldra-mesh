//! What touches the system: folders, automatic startup, interface
//! language and personal API keys (in the keychain).

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use veldra_core::interface::InterfacePrefs;
use veldra_core::paths;
use veldra_core::secrets::ApiKey;

use crate::commands::{blocking, CommandResult};
use crate::keycheck;
use crate::state::AppState;

#[tauri::command]
pub async fn pick_folder(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

/// Picks any file ("Create a torrent" tool).
#[tauri::command]
pub async fn pick_file(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

/// Picks an existing .torrent file (sharing a folder already published elsewhere).
#[tauri::command]
pub async fn pick_torrent_file(app: tauri::AppHandle) -> CommandResult<Option<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .add_filter("Torrent", &["torrent"])
            .blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned()))
    })
    .await
}

/// Picks one or more .torrent files (then associated with their element).
#[tauri::command]
pub async fn pick_torrent_files(app: tauri::AppHandle) -> CommandResult<Vec<String>> {
    blocking(move || {
        Ok(app
            .dialog()
            .file()
            .add_filter("Torrent", &["torrent"])
            .blocking_pick_files()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect())
    })
    .await
}

/// Opens an existing folder in the file manager.
#[tauri::command]
pub fn open_folder(path: String) -> CommandResult<()> {
    let dir = PathBuf::from(path)
        .canonicalize()
        .ok()
        .filter(|p| p.is_dir())
        .ok_or("Ce dossier n'existe pas (encore).")?;
    let opener = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    veldra_core::process::command(opener)
        .arg(dir)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Impossible d'ouvrir le dossier.".to_owned())
}

/// Only these YouTube pages are opened.
pub fn is_youtube(url: &str) -> bool {
    (url.starts_with("https://www.youtube.com/watch?v=")
        || url.starts_with("https://www.youtube.com/results?"))
        && url.bytes().all(|b| b.is_ascii_graphic())
}

/// Opens a YouTube page in the system browser.
pub fn open_youtube(url: &str) -> CommandResult<()> {
    if !is_youtube(url) {
        return Err("Bande-annonce introuvable.".into());
    }
    open_in_browser(url)
}

/// Official WireGuard download page (VPN on Windows).
const WIREGUARD_DOWNLOAD: &str = "https://www.wireguard.com/install/";

/// Opens the official WireGuard page: fixed address, nothing comes from
/// the interface. Veldra never installs WireGuard itself.
#[tauri::command]
pub fn open_wireguard_download() -> CommandResult<()> {
    open_in_browser(WIREGUARD_DOWNLOAD)
}

/// Magnet link openable by the system: `magnet:?…xt=urn:btih:…`, without
/// space or control character (nothing that could pass for an option).
pub fn is_magnet(link: &str) -> bool {
    link.starts_with("magnet:?")
        && link.len() < 8192
        && link.to_ascii_lowercase().contains("xt=urn:btih:")
        && link.bytes().all(|b| b.is_ascii_graphic())
}

/// "Where to download › Magnet link": the software the system associates with
/// magnet links (µTorrent, BitTorrent, qBittorrent...) receives the link.
#[tauri::command]
pub fn open_magnet(magnet: String) -> CommandResult<()> {
    let magnet = magnet.trim();
    if !is_magnet(magnet) {
        return Err("Ce n'est pas un lien magnet valide.".into());
    }
    open_in_browser(magnet).map_err(|_| {
        "Aucun logiciel n'ouvre les liens magnet sur ce PC : installez votre logiciel \
         torrent ou associez-le aux liens magnet."
            .to_owned()
    })
}

pub fn open_in_browser(url: &str) -> CommandResult<()> {
    let mut command = if cfg!(windows) {
        // `start` reads `&` as a separator: rundll32 opens the address as is.
        let mut c = veldra_core::process::command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        veldra_core::process::command("xdg-open")
    };
    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|_| "Impossible d'ouvrir le navigateur.".to_owned())
}

/// Enables or removes launching the service at PC startup.
#[tauri::command]
pub async fn set_autostart(enabled: bool) -> CommandResult<()> {
    blocking(move || {
        let action = if enabled { "install" } else { "disable" };
        let status = crate::service::spawn(action)
            .and_then(|mut c| c.wait())
            .map_err(|_| "Le service de Veldra est introuvable.".to_owned())?;
        if status.success() {
            Ok(())
        } else {
            Err("Le système a refusé la modification du démarrage automatique.".into())
        }
    })
    .await
}

#[tauri::command]
pub fn interface_get() -> InterfacePrefs {
    InterfacePrefs::load(&paths::interface_file())
}

#[tauri::command]
pub fn interface_set(prefs: InterfacePrefs) -> CommandResult<InterfacePrefs> {
    let prefs = prefs.sanitized();
    prefs
        .save(&paths::interface_file())
        .map_err(|_| "Impossible d'enregistrer la langue.".to_owned())?;
    Ok(prefs)
}

#[derive(Serialize)]
pub struct ApiKeyState {
    id: &'static str,
    /// Last four characters, to recognize the key without displaying it.
    hint: Option<String>,
}

#[tauri::command]
pub async fn api_keys(state: State<'_, AppState>) -> CommandResult<Vec<ApiKeyState>> {
    let secrets = Arc::clone(&state.secrets);
    blocking(move || {
        ApiKey::ALL
            .into_iter()
            .map(|k| {
                let value = k.get(secrets.as_ref()).map_err(|e| e.to_string())?;
                Ok(ApiKeyState {
                    id: k.id(),
                    hint: value.map(|v| {
                        v.chars()
                            .rev()
                            .take(4)
                            .collect::<Vec<_>>()
                            .into_iter()
                            .rev()
                            .collect()
                    }),
                })
            })
            .collect()
    })
    .await
}

#[tauri::command]
pub async fn api_key_set(
    id: String,
    value: String,
    state: State<'_, AppState>,
) -> CommandResult<()> {
    let key = ApiKey::parse(&id).ok_or("Clé inconnue.")?;
    if value.len() > 512 || value.chars().any(char::is_control) {
        return Err("Cette clé n'a pas un format valable.".into());
    }
    let secrets = Arc::clone(&state.secrets);
    blocking(move || key.set(secrets.as_ref(), &value).map_err(|e| e.to_string())).await
}

/// Verifies a key with its service (see `keycheck`).
#[tauri::command]
pub async fn api_key_test(id: String, state: State<'_, AppState>) -> CommandResult<bool> {
    let key = ApiKey::parse(&id).ok_or("Clé inconnue.")?;
    let secrets = Arc::clone(&state.secrets);
    let read = move |k: ApiKey| {
        let s = Arc::clone(&secrets);
        async move {
            blocking(move || k.get(s.as_ref()).map_err(|e| e.to_string()))
                .await?
                .ok_or_else(|| "Aucune clé enregistrée.".to_owned())
        }
    };
    let client = keycheck::http_client()?;
    match key {
        ApiKey::Tmdb => keycheck::tmdb(&client, &read(ApiKey::Tmdb).await?).await,
        ApiKey::AcoustId => keycheck::acoustid(&client, &read(ApiKey::AcoustId).await?).await,
        ApiKey::GoogleBooks => {
            keycheck::google_books(&client, &read(ApiKey::GoogleBooks).await?).await
        }
        ApiKey::OpenSubtitles => {
            keycheck::opensubtitles(&client, &read(ApiKey::OpenSubtitles).await?).await
        }
        ApiKey::IgdbClientId | ApiKey::IgdbClientSecret => {
            // Both are required: we say which one is missing.
            let id = read(ApiKey::IgdbClientId)
                .await
                .map_err(|_| "Il manque l'identifiant client IGDB.".to_owned())?;
            let secret = read(ApiKey::IgdbClientSecret)
                .await
                .map_err(|_| "Il manque le secret client IGDB : collez-le dans la ligne juste en dessous, puis testez.".to_owned())?;
            keycheck::twitch(&client, &id, &secret).await
        }
    }
}

#[cfg(test)]
mod magnet_tests {
    use super::is_magnet;

    #[test]
    fn only_real_magnet_links_are_opened() {
        assert!(is_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Film"
        ));
        assert!(!is_magnet("https://example.org/a.torrent"));
        assert!(!is_magnet("magnet:?dn=sans-empreinte"));
        assert!(!is_magnet("magnet:?xt=urn:btih:abc --option"));
        assert!(!is_magnet("magnet:?xt=urn:btih:abc\n"));
    }
}
