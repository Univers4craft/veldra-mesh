//! Relay to `/v1/torrents/<fingerprint>/trackers`: trackers added by
//! hand to a torrent being downloaded or shared.

use std::time::Duration;

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::{service, service_timeout};

/// Each tracker has 16 s at most to answer, all at the same time.
const CHECK_TIMEOUT: Duration = Duration::from_secs(25);
/// Removing then re-adding the torrent can take a few seconds.
const CHANGE_TIMEOUT: Duration = Duration::from_secs(30);

fn path(id: &str, rest: &str) -> CommandResult<String> {
    if id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("/v1/torrents/{id}/trackers{rest}"))
    } else {
        Err("Torrent introuvable.".into())
    }
}

#[tauri::command]
pub async fn torrent_trackers(id: String) -> CommandResult<Value> {
    service("GET", path(&id, "")?, None).await
}

#[tauri::command]
pub async fn torrent_trackers_add(id: String, urls: String) -> CommandResult<Value> {
    let body = json!({ "urls": urls });
    service_timeout("POST", path(&id, "")?, Some(body), CHANGE_TIMEOUT).await
}

#[tauri::command]
pub async fn torrent_trackers_remove(id: String, url: String) -> CommandResult<Value> {
    let body = json!({ "url": url });
    service_timeout("POST", path(&id, "/retirer")?, Some(body), CHANGE_TIMEOUT).await
}

#[tauri::command]
pub async fn torrent_trackers_check(id: String) -> CommandResult<Value> {
    service_timeout("POST", path(&id, "/verifier")?, None, CHECK_TIMEOUT).await
}
