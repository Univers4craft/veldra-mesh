//! Chat et messages privés, côté application.
//!
//! L'application signe tout avec l'identité de la session. Les messages
//! privés sont scellés ici, avant de partir vers le service, et ouverts ici
//! après la relève : la clé privée ne quitte pas l'application.

use serde::Deserialize;
use serde::Serialize;
use serde_json::{json, Value};
use tauri::State;
use veldra_core::interface::InterfacePrefs;
use veldra_core::messaging::{is_hex_key, Attachment, ChatMessage, DirectMessage, Presence};
use veldra_core::paths;
use veldra_core::seal::BoxKey;

use crate::commands::{blocking, CommandResult, LOCKED};
use crate::proxy::service;
use crate::state::AppState;

const NOT_SIGNED_IN: &str = "Vous n'êtes pas connecté.";
/// Salon par défaut tant qu'aucune langue n'est choisie.
const DEFAULT_ROOM: &str = "en";

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn room() -> String {
    InterfacePrefs::load(&paths::interface_file())
        .chat_room()
        .unwrap_or_else(|| DEFAULT_ROOM.to_owned())
}

/// Pièce jointe choisie dans l'interface (octets en base 64).
#[derive(Deserialize)]
pub struct NewAttachment {
    name: String,
    mime: String,
    data: String,
}

pub(crate) fn attachment(new: Option<NewAttachment>) -> CommandResult<Option<Attachment>> {
    use base64::Engine;
    let Some(new) = new else {
        return Ok(None);
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(new.data)
        .map_err(|_| "Fichier illisible.".to_owned())?;
    Attachment::new(&new.name, &new.mime, &bytes)
        .map(Some)
        .map_err(|e| e.to_string())
}

/// Exécute `f` avec la session ouverte (pseudo et identité).
fn with_session<T>(
    state: &State<'_, AppState>,
    f: impl FnOnce(&veldra_core::Session) -> CommandResult<T>,
) -> CommandResult<T> {
    let session = state.session.lock().map_err(|_| LOCKED)?;
    f(session.as_ref().ok_or(NOT_SIGNED_IN)?)
}

/// Signe de vie : annonce l'utilisateur (en ligne ou non) à son service.
#[tauri::command]
pub async fn messaging_heartbeat(online: bool, state: State<'_, AppState>) -> CommandResult<Value> {
    let node = service("GET", "/v1/messagerie/noeud".into(), None).await?;
    let node = node["node"].as_str().unwrap_or_default().to_owned();
    let room = room();
    let presence = with_session(&state, |s| {
        Ok(Presence::new(&s.identity, &s.pseudo, &room, &node, now()))
    })?;
    service(
        "POST",
        "/v1/messagerie/presence".into(),
        Some(json!({ "presence": presence, "online": online })),
    )
    .await?;
    Ok(json!({ "room": room, "me": presence.user }))
}

#[tauri::command]
pub async fn messaging_people() -> CommandResult<Value> {
    service("GET", "/v1/messagerie/annuaire".into(), None).await
}

/// Relais Veldra Mesh joints récemment (identifiants anonymes), pour le Maillage.
#[tauri::command]
pub async fn mesh_relays() -> CommandResult<Value> {
    service("GET", "/v1/maillage/relais".into(), None).await
}

/// Derniers messages du salon de l'utilisateur.
#[tauri::command]
pub async fn chat_messages() -> CommandResult<Value> {
    let room = room();
    let messages = service("GET", format!("/v1/messagerie/salon/{room}"), None).await?;
    Ok(json!({ "room": room, "messages": messages }))
}

#[tauri::command]
pub async fn chat_send(
    text: String,
    reply_to: Option<String>,
    attachment: Option<NewAttachment>,
    state: State<'_, AppState>,
) -> CommandResult<Value> {
    let room = room();
    let attachment = self::attachment(attachment)?;
    let message = with_session(&state, |s| {
        ChatMessage::with_attachment(
            &s.identity,
            &s.pseudo,
            &room,
            &text,
            reply_to,
            attachment,
            now(),
        )
        .map_err(|e| e.to_string())
    })?;
    service(
        "POST",
        "/v1/messagerie/salon".into(),
        Some(json!({ "message": message })),
    )
    .await?;
    Ok(json!(message))
}

#[derive(Serialize)]
struct Opened {
    row: i64,
    #[serde(flatten)]
    message: DirectMessage,
}

/// Relève la boîte aux lettres et ouvre les messages (après `after`).
#[tauri::command]
pub async fn direct_messages(after: i64, state: State<'_, AppState>) -> CommandResult<Value> {
    let (key, me) = with_session(&state, |s| {
        Ok((
            BoxKey::from_bytes(*s.identity.box_key().secret_bytes()),
            s.identity.public_key_hex(),
        ))
    })?;
    let raw = service(
        "GET",
        format!("/v1/messagerie/boite/{me}?apres={}", after.max(0)),
        None,
    )
    .await?;
    blocking(move || {
        let list = raw.as_array().cloned().unwrap_or_default();
        let last = list
            .iter()
            .filter_map(|v| v["row"].as_i64())
            .max()
            .unwrap_or(after);
        // Une enveloppe illisible ou mal signée est simplement ignorée.
        let opened: Vec<Opened> = list
            .iter()
            .filter_map(|v| {
                let row = v["row"].as_i64()?;
                let sealed = hex::decode(v["sealed"].as_str()?).ok()?;
                let message = DirectMessage::open_with(&key, &me, &sealed)?;
                Some(Opened { row, message })
            })
            .collect();
        Ok(json!({ "me": me, "last": last, "messages": opened }))
    })
    .await
}

#[tauri::command]
pub async fn direct_send(
    to: String,
    text: String,
    reply_to: Option<String>,
    attachment: Option<NewAttachment>,
    state: State<'_, AppState>,
) -> CommandResult<Value> {
    if !is_hex_key(&to) {
        return Err("Destinataire inconnu.".into());
    }
    let attachment = self::attachment(attachment)?;
    let (message, sealed) = with_session(&state, |s| {
        let m = DirectMessage::with_attachment(
            &s.identity,
            &s.pseudo,
            &to,
            &text,
            reply_to,
            attachment,
            now(),
        )
        .map_err(|e| e.to_string())?;
        let sealed = m.seal().map_err(|e| e.to_string())?;
        Ok((m, sealed))
    })?;
    service(
        "POST",
        "/v1/messagerie/prive".into(),
        Some(json!({
            "from": message.from,
            "to": message.to,
            "for_recipient": hex::encode(&sealed.for_recipient),
            "for_sender": hex::encode(&sealed.for_sender),
        })),
    )
    .await?;
    Ok(json!(message))
}

/// Nom, taille et lien magnet d'un .torrent reçu en pièce jointe.
#[tauri::command]
pub async fn torrent_preview(data: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/messagerie/torrent".into(),
        Some(json!({ "data": data })),
    )
    .await
}

/// Adresse du salon d'une fiche (l'identifiant passe dans l'URL).
fn fiche_salon_path(id: &str) -> CommandResult<String> {
    if id.len() == 32 && id.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(format!("/v1/catalogue/fiche/{id}/salon"))
    } else {
        Err("Fiche introuvable.".into())
    }
}

/// Salon de discussion d'une fiche : son nom (empreinte du torrent ou
/// identifiant de la fiche) et ses messages.
#[tauri::command]
pub async fn fiche_chat(id: String, state: State<'_, AppState>) -> CommandResult<Value> {
    let path = fiche_salon_path(&id)?;
    let me = with_session(&state, |s| Ok(s.identity.public_key_hex())).unwrap_or_default();
    let mut reply = service("GET", path, None).await?;
    reply["me"] = json!(me);
    Ok(reply)
}

/// Écrit dans le salon d'une fiche (texte seul). Le service fait la preuve
/// de travail avant de l'envoyer aux autres.
#[tauri::command]
pub async fn fiche_chat_send(
    id: String,
    text: String,
    reply_to: Option<String>,
    state: State<'_, AppState>,
) -> CommandResult<Value> {
    let path = fiche_salon_path(&id)?;
    let current = service("GET", path.clone(), None).await?;
    let room = current["room"].as_str().unwrap_or_default().to_owned();
    let message = with_session(&state, |s| {
        ChatMessage::new(&s.identity, &s.pseudo, &room, &text, reply_to, now())
            .map_err(|e| e.to_string())
    })?;
    let mut reply = service("POST", path, Some(json!({ "message": message }))).await?;
    reply["sent"] = json!(message);
    Ok(reply)
}

/// Personnes masquées dans les salons (langue et fiches).
#[tauri::command]
pub async fn chat_hidden() -> CommandResult<Value> {
    service("GET", "/v1/messagerie/masques".into(), None).await
}

#[tauri::command]
pub async fn chat_hide(user: String, pseudo: String) -> CommandResult<Value> {
    if !is_hex_key(&user) {
        return Err("Personne inconnue.".into());
    }
    service(
        "POST",
        "/v1/messagerie/masques".into(),
        Some(json!({ "user": user, "pseudo": pseudo })),
    )
    .await
}

#[tauri::command]
pub async fn chat_unhide(user: String) -> CommandResult<Value> {
    if !is_hex_key(&user) {
        return Err("Personne inconnue.".into());
    }
    service("DELETE", format!("/v1/messagerie/masques/{user}"), None).await
}
