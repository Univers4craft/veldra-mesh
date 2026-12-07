//! Relais vers les routes `/v1/serveur` du service (Réglages › Serveur).
//! Le mot de passe ou la clé SSH passe une seule fois, à l'enregistrement :
//! le service les range dans le trousseau.

use std::time::Duration;

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::{service, service_timeout};

/// Le serveur est joint par SSH : on lui laisse le temps de répondre.
const REMOTE_TIMEOUT: Duration = Duration::from_secs(60);

#[tauri::command]
pub async fn serveur_get() -> CommandResult<Value> {
    service("GET", "/v1/serveur".into(), None).await
}

#[tauri::command]
pub async fn serveur_save(config: Value) -> CommandResult<Value> {
    service("PUT", "/v1/serveur".into(), Some(config)).await
}

#[tauri::command]
pub async fn serveur_forget() -> CommandResult<Value> {
    service("DELETE", "/v1/serveur".into(), None).await
}

#[tauri::command]
pub async fn serveur_test() -> CommandResult<Value> {
    remote("POST", "tester", None).await
}

#[tauri::command]
pub async fn serveur_trust() -> CommandResult<Value> {
    remote("POST", "confiance", None).await
}

#[tauri::command]
pub async fn serveur_install() -> CommandResult<Value> {
    service("POST", "/v1/serveur/installer".into(), None).await
}

#[tauri::command]
pub async fn serveur_uninstall(with_data: bool) -> CommandResult<Value> {
    let body = json!({ "donnees": with_data });
    service("POST", "/v1/serveur/desinstaller".into(), Some(body)).await
}

#[tauri::command]
pub async fn serveur_job() -> CommandResult<Value> {
    service("GET", "/v1/serveur/tache".into(), None).await
}

#[tauri::command]
pub async fn serveur_state() -> CommandResult<Value> {
    remote("GET", "etat", None).await
}

#[tauri::command]
pub async fn serveur_config(config: Value) -> CommandResult<Value> {
    remote("PUT", "config", Some(config)).await
}

#[tauri::command]
pub async fn serveur_journal() -> CommandResult<Value> {
    remote("GET", "journal", None).await
}

#[tauri::command]
pub async fn serveur_action(action: String) -> CommandResult<Value> {
    remote("POST", "action", Some(json!({ "action": action }))).await
}

#[tauri::command]
pub async fn serveur_torznab(action: String) -> CommandResult<Value> {
    remote("POST", "torznab", Some(json!({ "action": action }))).await
}

async fn remote(method: &'static str, route: &str, body: Option<Value>) -> CommandResult<Value> {
    service_timeout(method, format!("/v1/serveur/{route}"), body, REMOTE_TIMEOUT).await
}
