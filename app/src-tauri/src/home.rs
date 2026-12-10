//! Relay to the home and request routes (see
//! `veldrad::home::api`): notifications, series tracking, seasons to
//! complete, share goals, duplicates and requests. The service redoes
//! all validations; here we only check the form of the values
//! put in an address.

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::service;

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// "tv:1403" or "movie:603".
fn is_work(work: &str) -> bool {
    work.split_once(':').is_some_and(|(kind, id)| {
        matches!(kind, "tv" | "movie")
            && !id.is_empty()
            && id.len() <= 12
            && id.bytes().all(|b| b.is_ascii_digit())
    })
}

fn invalid<T>() -> CommandResult<T> {
    Err("Demande invalide.".into())
}

#[tauri::command]
pub async fn notifications() -> CommandResult<Value> {
    service("GET", "/v1/notifications".into(), None).await
}

#[tauri::command]
pub async fn notifications_read() -> CommandResult<Value> {
    service("POST", "/v1/notifications/lues".into(), None).await
}

/// Removes a notification, or all without `id`.
#[tauri::command]
pub async fn notifications_remove(id: Option<u64>) -> CommandResult<Value> {
    match id {
        Some(id) => service("DELETE", format!("/v1/notifications/{id}"), None).await,
        None => service("DELETE", "/v1/notifications".into(), None).await,
    }
}

#[tauri::command]
pub async fn follows_list() -> CommandResult<Value> {
    service("GET", "/v1/suivis".into(), None).await
}

#[tauri::command]
pub async fn follow_add(work: String, title: String) -> CommandResult<Value> {
    if !is_work(&work) {
        return invalid();
    }
    let body = json!({ "work": work, "title": title });
    service("POST", "/v1/suivis".into(), Some(body)).await
}

#[tauri::command]
pub async fn follow_set(work: String, quality: String, auto: bool) -> CommandResult<Value> {
    if !is_work(&work) {
        return invalid();
    }
    let body = json!({ "quality": quality, "auto": auto });
    service("PUT", format!("/v1/suivis/{work}"), Some(body)).await
}

#[tauri::command]
pub async fn follow_remove(work: String) -> CommandResult<Value> {
    if !is_work(&work) {
        return invalid();
    }
    service("DELETE", format!("/v1/suivis/{work}"), None).await
}

#[tauri::command]
pub async fn follows_seen() -> CommandResult<Value> {
    service("POST", "/v1/suivis/vus".into(), None).await
}

/// Large background image of a followed series.
#[tauri::command]
pub async fn follow_backdrop(work: String) -> CommandResult<Value> {
    if !is_work(&work) {
        return invalid();
    }
    service("GET", format!("/v1/suivis/fond/{work}"), None).await
}

#[tauri::command]
pub async fn follows_seasons() -> CommandResult<Value> {
    service("GET", "/v1/suivis/saisons".into(), None).await
}

#[tauri::command]
pub async fn goals_get() -> CommandResult<Value> {
    service("GET", "/v1/objectifs".into(), None).await
}

#[tauri::command]
pub async fn goals_set(rules: Value) -> CommandResult<Value> {
    service("PUT", "/v1/objectifs".into(), Some(rules)).await
}

/// Goal specific to a torrent; `None` goes back to the general goal.
#[tauri::command]
pub async fn goal_set(id: String, target: Option<Value>) -> CommandResult<Value> {
    if !is_hex(&id, 40) {
        return invalid();
    }
    match target {
        Some(t) => service("PUT", format!("/v1/objectifs/{id}"), Some(t)).await,
        None => service("DELETE", format!("/v1/objectifs/{id}"), None).await,
    }
}

#[tauri::command]
pub async fn duplicates() -> CommandResult<Value> {
    service("GET", "/v1/doublons".into(), None).await
}

/// What the user already has of a listing, before downloading it.
#[tauri::command]
pub async fn duplicates_of(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Ok(json!([]));
    }
    service("GET", format!("/v1/doublons/fiche/{id}"), None).await
}

#[tauri::command]
pub async fn wishes_list() -> CommandResult<Value> {
    service("GET", "/v1/demandes".into(), None).await
}

#[tauri::command]
pub async fn wishes_search(query: String) -> CommandResult<Value> {
    // Only the encoded text goes in the address.
    let q: String = query.chars().take(100).collect();
    let mut encoded = String::new();
    for b in q.trim().bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => encoded.push(b as char),
            b' ' => encoded.push('+'),
            _ => encoded.push_str(&format!("%{b:02X}")),
        }
    }
    service("GET", format!("/v1/demandes/recherche?q={encoded}"), None).await
}

#[tauri::command]
pub async fn wish_add(kind: String, tmdb: u64, pseudo: String) -> CommandResult<Value> {
    let body = json!({ "kind": kind, "tmdb": tmdb, "pseudo": pseudo });
    service("POST", "/v1/demandes".into(), Some(body)).await
}

#[tauri::command]
pub async fn wish_withdraw(work: String) -> CommandResult<Value> {
    if !is_work(&work) {
        return invalid();
    }
    service("DELETE", format!("/v1/demandes/{work}"), None).await
}
