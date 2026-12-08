//! Relais vers les routes `/v1/seedbox` du service. Le mot de passe passe
//! une seule fois, à l'enregistrement : le service le range dans le trousseau.

use std::time::Duration;

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::{service, service_timeout};

/// La seedbox est sur Internet : on lui laisse plus de temps qu'au service.
const SEEDBOX_TIMEOUT: Duration = Duration::from_secs(30);

#[tauri::command]
pub async fn seedbox_get() -> CommandResult<Value> {
    service("GET", "/v1/seedbox".into(), None).await
}

#[tauri::command]
pub async fn seedbox_save(
    kind: String,
    url: String,
    username: String,
    password: Option<String>,
) -> CommandResult<Value> {
    let body = json!({ "kind": kind, "url": url, "username": username, "password": password });
    service("PUT", "/v1/seedbox".into(), Some(body)).await
}

#[tauri::command]
pub async fn seedbox_forget() -> CommandResult<Value> {
    service("DELETE", "/v1/seedbox".into(), None).await
}

#[tauri::command]
pub async fn seedbox_status() -> CommandResult<Value> {
    service_timeout("GET", "/v1/seedbox/etat".into(), None, SEEDBOX_TIMEOUT).await
}

#[tauri::command]
pub async fn seedbox_send(magnet: String) -> CommandResult<Value> {
    let body = json!({ "magnet": magnet });
    service_timeout(
        "POST",
        "/v1/seedbox/envoyer".into(),
        Some(body),
        SEEDBOX_TIMEOUT,
    )
    .await
}

#[tauri::command]
pub async fn seedbox_publish(
    hash: String,
    category: Option<String>,
    pseudo: Option<String>,
) -> CommandResult<Value> {
    let body = json!({ "hash": hash, "category": category, "pseudo": pseudo.unwrap_or_default() });
    service_timeout(
        "POST",
        "/v1/seedbox/publier".into(),
        Some(body),
        SEEDBOX_TIMEOUT,
    )
    .await
}

#[tauri::command]
pub async fn seedbox_unpublish(hash: String) -> CommandResult<Value> {
    if !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("Empreinte de torrent invalide.".into());
    }
    service("DELETE", format!("/v1/seedbox/publier/{hash}"), None).await
}

// « Où télécharger » : réglage, test et envoi au logiciel torrent de ce PC.

#[tauri::command]
pub async fn destination_get() -> CommandResult<Value> {
    service("GET", "/v1/destination".into(), None).await
}

#[tauri::command]
pub async fn destination_save(mode: Option<String>, client: Option<Value>) -> CommandResult<Value> {
    let body = json!({ "mode": mode, "client": client });
    service("PUT", "/v1/destination".into(), Some(body)).await
}

#[tauri::command]
pub async fn client_test() -> CommandResult<Value> {
    service_timeout(
        "POST",
        "/v1/destination/tester".into(),
        None,
        SEEDBOX_TIMEOUT,
    )
    .await
}

#[tauri::command]
pub async fn client_send(magnet: String) -> CommandResult<Value> {
    let body = json!({ "magnet": magnet });
    service_timeout(
        "POST",
        "/v1/destination/envoyer".into(),
        Some(body),
        SEEDBOX_TIMEOUT,
    )
    .await
}
