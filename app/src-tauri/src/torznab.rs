//! Relais vers les routes `/v1/torznab` du service (Réglages › Torznab).

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::service;

#[tauri::command]
pub async fn torznab_get() -> CommandResult<Value> {
    service("GET", "/v1/torznab".into(), None).await
}

#[tauri::command]
pub async fn torznab_renew_key() -> CommandResult<Value> {
    service("POST", "/v1/torznab/cle".into(), None).await
}

#[tauri::command]
pub async fn torznab_set_lan(lan: bool) -> CommandResult<Value> {
    service("PUT", "/v1/torznab".into(), Some(json!({ "lan": lan }))).await
}
