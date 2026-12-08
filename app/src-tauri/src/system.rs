//! Ce qui touche au système : dossiers, démarrage automatique, langue de
//! l'interface et clés d'API personnelles (dans le trousseau).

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

/// Choisit n'importe quel fichier (outil « Créer un torrent »).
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

/// Choisit un fichier .torrent existant (partage d'un dossier déjà publié ailleurs).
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

/// Choisit un ou plusieurs .torrent (associés ensuite à leur élément).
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

/// Ouvre un dossier existant dans le gestionnaire de fichiers.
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

/// Seules ces pages de YouTube sont ouvertes.
pub fn is_youtube(url: &str) -> bool {
    (url.starts_with("https://www.youtube.com/watch?v=")
        || url.starts_with("https://www.youtube.com/results?"))
        && url.bytes().all(|b| b.is_ascii_graphic())
}

/// Ouvre une page de YouTube dans le navigateur du système.
pub fn open_youtube(url: &str) -> CommandResult<()> {
    if !is_youtube(url) {
        return Err("Bande-annonce introuvable.".into());
    }
    open_in_browser(url)
}

/// Page officielle de téléchargement de WireGuard (VPN sous Windows).
const WIREGUARD_DOWNLOAD: &str = "https://www.wireguard.com/install/";

/// Ouvre la page officielle de WireGuard : adresse fixe, rien ne vient de
/// l'interface. Veldra n'installe jamais WireGuard lui-même.
#[tauri::command]
pub fn open_wireguard_download() -> CommandResult<()> {
    open_in_browser(WIREGUARD_DOWNLOAD)
}

/// Lien magnet ouvrable par le système : `magnet:?…xt=urn:btih:…`, sans
/// espace ni caractère de contrôle (rien qui puisse passer pour une option).
pub fn is_magnet(link: &str) -> bool {
    link.starts_with("magnet:?")
        && link.len() < 8192
        && link.to_ascii_lowercase().contains("xt=urn:btih:")
        && link.bytes().all(|b| b.is_ascii_graphic())
}

/// « Où télécharger › Lien magnet » : le logiciel que le système associe aux
/// liens magnet (µTorrent, BitTorrent, qBittorrent…) reçoit le lien.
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
        // `start` lit `&` comme un séparateur : rundll32 ouvre l'adresse telle quelle.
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

/// Active ou retire le lancement du service au démarrage du PC.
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
    /// Quatre derniers caractères, pour reconnaître la clé sans l'afficher.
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

/// Vérifie une clé auprès de son service (voir `keycheck`).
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
            // Les deux sont nécessaires : on dit lequel manque.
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
    fn seuls_les_vrais_liens_magnet_sont_ouverts() {
        assert!(is_magnet(
            "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=Film"
        ));
        assert!(!is_magnet("https://example.org/a.torrent"));
        assert!(!is_magnet("magnet:?dn=sans-empreinte"));
        assert!(!is_magnet("magnet:?xt=urn:btih:abc --option"));
        assert!(!is_magnet("magnet:?xt=urn:btih:abc\n"));
    }
}
