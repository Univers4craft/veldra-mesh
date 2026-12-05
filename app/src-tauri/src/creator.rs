//! « Écrire au créateur » : le mot est scellé ici, sur ce PC, pour la clé
//! du créateur ; le service ne voit qu'une lettre illisible qu'il fait
//! circuler. Le créateur, lui, ouvre les lettres avec sa clé du trousseau.

use serde::Serialize;
use serde_json::{json, Value};
use veldra_core::creator_mail::{Letter, Note, MAX_IMAGES};
use veldra_core::keychain::Keychain;
use veldra_core::release;

use crate::commands::{blocking, CommandResult};
use crate::messaging::{attachment, NewAttachment};
use crate::proxy::service;

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[tauri::command]
pub async fn creator_write(text: String, images: Vec<NewAttachment>) -> CommandResult<Value> {
    if images.len() > MAX_IMAGES {
        return Err("Trois images au plus.".into());
    }
    let letter = blocking(move || {
        let images = images
            .into_iter()
            .map(|a| attachment(Some(a)))
            .collect::<CommandResult<Vec<_>>>()?
            .into_iter()
            .flatten()
            .collect();
        let note = Note {
            text: text.trim().to_owned(),
            images,
            version: release::current_build().to_string(),
            at: now(),
        };
        // La preuve de travail prend quelques secondes : hors du fil principal.
        note.send().map_err(|e| e.to_string())
    })
    .await?;
    service(
        "POST",
        "/v1/createur".into(),
        Some(serde_json::to_value(letter).unwrap_or_default()),
    )
    .await
}

#[derive(Serialize)]
struct Opened {
    id: String,
    #[serde(flatten)]
    note: Note,
}

/// Lettres reçues, si la clé du créateur est sur ce PC.
#[tauri::command]
pub async fn creator_inbox() -> CommandResult<Value> {
    let Some(creator) = blocking(|| Ok(release::stored_creator(&Keychain))).await? else {
        return Ok(json!({ "creator": false, "notes": [] }));
    };
    let letters: Vec<Letter> =
        serde_json::from_value(service("GET", "/v1/createur/lettres".into(), None).await?)
            .unwrap_or_default();
    let notes: Vec<Opened> = letters
        .iter()
        .filter_map(|l| {
            Some(Opened {
                id: l.id(),
                note: Note::open(&creator, l)?,
            })
        })
        .collect();
    Ok(json!({ "creator": true, "notes": notes }))
}
