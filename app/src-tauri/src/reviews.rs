//! Relay to the rating and review routes of a listing (see
//! `veldrad::reviews`). The service redoes all validations; here we
//! only check the identifier put in the address.

use serde_json::{json, Value};

use crate::commands::CommandResult;
use crate::proxy::service;

fn path(id: &str) -> CommandResult<String> {
    if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("/v1/catalogue/fiche/{id}/avis"))
    } else {
        Err("Fiche introuvable.".into())
    }
}

#[tauri::command]
pub async fn listing_reviews(id: String) -> CommandResult<Value> {
    service("GET", path(&id)?, None).await
}

#[tauri::command]
pub async fn listing_review_write(
    id: String,
    rating: u8,
    text: String,
    pseudo: String,
) -> CommandResult<Value> {
    let body = json!({ "rating": rating, "text": text, "pseudo": pseudo });
    service("POST", path(&id)?, Some(body)).await
}

#[tauri::command]
pub async fn listing_review_withdraw(id: String) -> CommandResult<Value> {
    service("DELETE", path(&id)?, None).await
}
