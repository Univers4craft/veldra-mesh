//! Relay to the `/v1/serveur` routes of the service (Settings › Server).
//! The password or the SSH key goes through only once, at registration:
//! the service stores them in the keychain.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use veldra_core::fsutil;
use veldra_core::server_key::{self, ServerKeys};
use veldra_core::web_account::{self, WebAccount};

use crate::commands::{blocking, message, CommandResult, LOCKED};
use crate::proxy::{service, service_timeout};
use crate::state::AppState;

/// The server is reached over SSH: it is given time to answer.
const REMOTE_TIMEOUT: Duration = Duration::from_secs(60);

#[tauri::command]
pub async fn server_get() -> CommandResult<Value> {
    service("GET", "/v1/serveur".into(), None).await
}

#[tauri::command]
pub async fn server_save(config: Value) -> CommandResult<Value> {
    service("PUT", "/v1/serveur".into(), Some(config)).await
}

#[tauri::command]
pub async fn server_delete(id: String) -> CommandResult<Value> {
    // Internal identifier ("c1"...): nothing else goes in the path.
    if id.is_empty() || id.len() > 16 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Connexion inconnue.".into());
    }
    service("DELETE", format!("/v1/serveur/connexions/{id}"), None).await
}

#[tauri::command]
pub async fn server_connect(id: String) -> CommandResult<Value> {
    remote("POST", "connecter", Some(json!({ "id": id }))).await
}

#[tauri::command]
pub async fn server_disconnect() -> CommandResult<Value> {
    service("POST", "/v1/serveur/deconnecter".into(), None).await
}

/// Opens the relay ports in the server firewall (ufw, firewalld).
#[tauri::command]
pub async fn server_firewall(ports: Value) -> CommandResult<Value> {
    remote("POST", "pare-feu", Some(ports)).await
}

#[tauri::command]
pub async fn server_trust() -> CommandResult<Value> {
    remote("POST", "confiance", None).await
}

#[tauri::command]
pub async fn server_install() -> CommandResult<Value> {
    service("POST", "/v1/serveur/installer".into(), None).await
}

#[tauri::command]
pub async fn server_uninstall(with_data: bool) -> CommandResult<Value> {
    let body = json!({ "donnees": with_data });
    service("POST", "/v1/serveur/desinstaller".into(), Some(body)).await
}

#[tauri::command]
pub async fn server_job() -> CommandResult<Value> {
    service("GET", "/v1/serveur/tache".into(), None).await
}

#[tauri::command]
pub async fn server_state() -> CommandResult<Value> {
    remote("GET", "etat", None).await
}

#[tauri::command]
pub async fn server_config(config: Value) -> CommandResult<Value> {
    remote("PUT", "config", Some(config)).await
}

#[tauri::command]
pub async fn server_log() -> CommandResult<Value> {
    remote("GET", "journal", None).await
}

#[tauri::command]
pub async fn server_action(action: String) -> CommandResult<Value> {
    remote("POST", "action", Some(json!({ "action": action }))).await
}

#[tauri::command]
pub async fn server_torznab(action: String) -> CommandResult<Value> {
    remote("POST", "torznab", Some(json!({ "action": action }))).await
}

/// Account of the server web page: same username and same password as
/// the application. Called after each login with password and each
/// password change; sends nothing new if nothing has changed
/// (same username, same password), so as not to close the sessions
/// open on the web page. Never blocks login.
pub fn sync_web_account(pseudo: String, fingerprint: String, password: String) {
    tauri::async_runtime::spawn(async move {
        let current = service("GET", "/v1/serveur/compte".into(), None)
            .await
            .unwrap_or(Value::Null);
        let account = blocking(move || {
            let same = current["pseudo"].as_str() == Some(pseudo.as_str())
                && current["fingerprint"].as_str() == Some(fingerprint.as_str())
                && match (
                    current["salt"].as_str().and_then(|s| hex::decode(s).ok()),
                    current["iterations"].as_u64(),
                    current["check"].as_str(),
                ) {
                    (Some(salt), Some(iterations), Some(check)) => {
                        let key =
                            web_account::pbkdf2(password.as_bytes(), &salt, iterations as u32);
                        web_account::proof(&key, "veldra-verification") == check
                    }
                    _ => false,
                };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Ok::<_, String>((!same).then(|| WebAccount::new(&pseudo, &fingerprint, &password, now)))
        })
        .await;
        if let Ok(Some(account)) = account {
            if let Ok(value) = serde_json::to_value(&account) {
                let _ = service("PUT", "/v1/serveur/compte".into(), Some(value)).await;
            }
        }
    });
}

/// Server web page: sends the account right away (account password
/// verified first), for whoever logs in without retyping it.
#[tauri::command]
pub async fn server_web_account(
    password: String,
    state: State<'_, AppState>,
) -> CommandResult<Value> {
    let (key, pseudo, fingerprint) = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        let s = guard.as_ref().ok_or("Vous n'êtes pas connecté.")?;
        (
            s.identity.public_key_hex(),
            s.pseudo.clone(),
            s.identity.fingerprint(),
        )
    };
    let store = Arc::clone(&state.store);
    let checked = password.clone();
    blocking(move || store.export(&key, &checked).map(|_| ()).map_err(message)).await?;
    let account = blocking(move || {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Ok(WebAccount::new(&pseudo, &fingerprint, &password, now))
    })
    .await?;
    let value = serde_json::to_value(&account).map_err(|e| e.to_string())?;
    service("PUT", "/v1/serveur/compte".into(), Some(value)).await
}

/// Server web page: turn it on or off, and choose its access
/// (`public`, `reseau`, `tunnel`).
#[tauri::command]
pub async fn server_web_page(active: bool, access: String) -> CommandResult<Value> {
    remote(
        "PUT",
        "pageweb",
        Some(json!({ "active": active, "acces": access })),
    )
    .await
}

/// Opens the server web page in the system browser (through the
/// SSH tunnel if that is the chosen access). Returns the opened address.
#[tauri::command]
pub async fn server_web_open() -> CommandResult<Value> {
    let reply = remote("POST", "pageweb/ouvrir", None).await?;
    let url = reply["url"].as_str().unwrap_or_default().to_owned();
    if !web_page_url_ok(&url) {
        return Err("Adresse de la page web invalide.".into());
    }
    crate::system::open_in_browser(&url)?;
    Ok(json!({ "url": url }))
}

/// Only a simple http(s) address, without space or character that
/// could pass for an option.
fn web_page_url_ok(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() < 300
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"[]:./-_".contains(&b))
}

/// Token prepared for the installation file of a container.
#[tauri::command]
pub async fn server_prepared_token() -> CommandResult<Value> {
    remote("GET", "jeton-prepare", None).await
}

/// Looks for Veldra Mesh containers on the local network.
#[tauri::command]
pub async fn server_find() -> CommandResult<Value> {
    remote("POST", "trouver", None).await
}

/// Registers a found container (with the prepared token).
#[tauri::command]
pub async fn server_adopt(host: String) -> CommandResult<Value> {
    remote("POST", "adopter", Some(json!({ "host": host }))).await
}

/// Saves an installation file (docker-compose.yml, Unraid
/// template...) where the user chooses. Nothing if the window is closed.
#[tauri::command]
pub async fn server_save_text(
    name: String,
    content: String,
    app: tauri::AppHandle,
) -> CommandResult<Option<String>> {
    blocking(move || {
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(&name)
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        // The file carries the container token: readable by this account only.
        fsutil::write_private(&target, content.as_bytes())
            .map_err(|_| "Impossible d'écrire le fichier.".to_owned())?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

/// Server alerts (offline, disk almost full, updates).
#[tauri::command]
pub async fn server_alerts() -> CommandResult<Value> {
    service("GET", "/v1/serveur/alertes".into(), None).await
}

#[tauri::command]
pub async fn server_alerts_save(prefs: Value) -> CommandResult<Value> {
    service("PUT", "/v1/serveur/alertes".into(), Some(prefs)).await
}

/// Server key: fingerprint and date of the copy kept on this PC.
#[tauri::command]
pub async fn server_key_info() -> CommandResult<Value> {
    service("GET", "/v1/serveur/cle".into(), None).await
}

/// Saves the server key in a `.veldra-serveur` file, encrypted
/// by the account password (verified first). Returns the path, or
/// nothing if the user closed the save window.
#[tauri::command]
pub async fn server_key_save(
    password: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Option<String>> {
    let key = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        guard
            .as_ref()
            .ok_or("Vous n'êtes pas connecté.")?
            .identity
            .public_key_hex()
    };
    let store = Arc::clone(&state.store);
    {
        let (key, password) = (key.clone(), password.clone());
        // The account password confirms that it is really its holder.
        blocking(move || store.export(&key, &password).map(|_| ()).map_err(message)).await?;
    }
    let value =
        service_timeout("POST", "/v1/serveur/cle/lire".into(), None, REMOTE_TIMEOUT).await?;
    let keys: ServerKeys =
        serde_json::from_value(value).map_err(|_| "Réponse illisible.".to_owned())?;
    blocking(move || {
        let sealed =
            server_key::seal(&keys, &password, Default::default()).map_err(|e| e.to_string())?;
        let host: String = keys
            .host
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let name = format!("veldra-serveur-{host}.{}", server_key::EXTENSION);
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(name)
            .add_filter("Veldra Mesh", &[server_key::EXTENSION])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        let target = if target
            .extension()
            .is_some_and(|e| e == server_key::EXTENSION)
        {
            target
        } else {
            let mut name = target.into_os_string();
            name.push(format!(".{}", server_key::EXTENSION));
            name.into()
        };
        fsutil::write_private(&target, &sealed)
            .map_err(|_| "Impossible d'écrire le fichier de sauvegarde.".to_owned())?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

/// Puts the key back on the server: from a chosen `.veldra-serveur` file
/// (with its password), or from the copy on this PC (`copy`). Returns
/// nothing if the user closed the choice window.
#[tauri::command]
pub async fn server_key_restore(
    password: String,
    copy: bool,
    app: tauri::AppHandle,
) -> CommandResult<Option<Value>> {
    let body = if copy {
        json!({ "copie": true })
    } else {
        let keys = blocking(move || {
            let Some(path) = app
                .dialog()
                .file()
                .add_filter("Veldra Mesh", &[server_key::EXTENSION])
                .blocking_pick_file()
                .and_then(|p| p.into_path().ok())
            else {
                return Ok(None);
            };
            let raw = std::fs::read(&path).map_err(|_| "Fichier illisible.".to_owned())?;
            server_key::open(&raw, &password)
                .map(Some)
                .map_err(|e| e.to_string())
        })
        .await?;
        let Some(keys) = keys else { return Ok(None) };
        serde_json::to_value(keys).map_err(|e| e.to_string())?
    };
    service_timeout("PUT", "/v1/serveur/cle".into(), Some(body), REMOTE_TIMEOUT)
        .await
        .map(Some)
}

async fn remote(method: &'static str, route: &str, body: Option<Value>) -> CommandResult<Value> {
    service_timeout(method, format!("/v1/serveur/{route}"), body, REMOTE_TIMEOUT).await
}

#[cfg(test)]
mod tests {
    use super::web_page_url_ok;

    #[test]
    fn web_page_addresses() {
        assert!(web_page_url_ok("https://51.38.1.2:47821/"));
        assert!(web_page_url_ok("http://localhost:47821/"));
        assert!(web_page_url_ok("http://[fd00::1]:47821/"));
        assert!(!web_page_url_ok("file:///etc/passwd"));
        assert!(!web_page_url_ok("https://a b"));
        assert!(!web_page_url_ok("https://a/?x=1&y=2"));
    }
}
