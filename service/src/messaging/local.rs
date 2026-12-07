//! Routes de l'API locale pour l'application : présence, annuaire, chat et
//! boîte aux lettres. Le service ne voit jamais un message privé en clair :
//! l'application scelle avant d'envoyer et ouvre après avoir relevé.

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};
use veldra_core::messaging::{is_hex_key, is_room, ChatMessage, Presence};

use super::{now, Messaging};
use crate::api::{body, body_up_to, Reply};

/// Un message privé avec pièce jointe : deux exemplaires scellés, en hexadécimal.
const MAX_MESSAGE_BODY: u64 = 4 * 1024 * 1024;

#[derive(Deserialize)]
struct PresenceUpdate {
    presence: Presence,
    online: bool,
}

#[derive(Deserialize)]
struct NewChat {
    message: ChatMessage,
}

#[derive(Deserialize)]
struct Hide {
    user: String,
    #[serde(default)]
    pseudo: String,
}

#[derive(Deserialize)]
struct Forget {
    rows: Vec<i64>,
}

/// Messages effacés d'un coup, au plus (une boîte en garde bien moins).
const MAX_FORGET: usize = 10_000;

#[derive(Deserialize)]
struct TorrentFile {
    /// Contenu du .torrent en base 64.
    data: String,
}

#[derive(Deserialize)]
struct NewDirect {
    from: String,
    to: String,
    for_recipient: String,
    for_sender: String,
}

/// `path` sans « /v1/messagerie/ », `query` sans « ? ».
pub fn route(m: &Messaging, request: &mut Request, path: &[&str], query: &str) -> Reply {
    let refused = |e: &str| (400u16, e.to_owned());
    match (request.method().clone(), path) {
        (Method::Get, ["noeud"]) => Ok(json!({ "node": m.node_hex() })),
        (Method::Post, ["presence"]) => {
            let up: PresenceUpdate = body(request)?;
            m.set_presence(up.presence, up.online).map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Get, ["annuaire"]) => {
            let people = m.directory.lock().map(|d| d.people()).unwrap_or_default();
            Ok(json!(people))
        }
        (Method::Get, ["salon", room]) if is_room(room) => {
            let hidden = m.hidden_users();
            let list: Vec<ChatMessage> = m
                .rooms
                .lock()
                .map(|r| r.recent(room, now()))
                .unwrap_or_default()
                .into_iter()
                .filter(|msg| !hidden.contains(&msg.from))
                .collect();
            Ok(json!(list))
        }
        // Personnes bloquées (salons de langue et de fiche, messages privés).
        (Method::Get, ["masques"]) => Ok(json!(m.hidden())),
        (Method::Post, ["masques"]) => {
            let h: Hide = body(request)?;
            m.hide(&h.user, &h.pseudo).map_err(refused)?;
            Ok(json!(m.hidden()))
        }
        (Method::Delete, ["masques", user]) if is_hex_key(user) => {
            m.unhide(user).map_err(refused)?;
            Ok(json!(m.hidden()))
        }
        (Method::Post, ["salon"]) => {
            let new: NewChat = body_up_to(request, MAX_MESSAGE_BODY)?;
            m.post_chat(new.message).map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Get, ["boite", owner]) if is_hex_key(owner) => {
            let after = query
                .strip_prefix("apres=")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            let store = m
                .store
                .lock()
                .map_err(|_| (500, "Erreur interne.".to_owned()))?;
            let list = store
                .mailbox(owner, after)
                .map_err(|_| (500, "Erreur interne.".to_owned()))?;
            Ok(json!(list))
        }
        // Effacer une conversation de ce PC, ou les messages d'une personne
        // bloquée : l'application ouvre les enveloppes et donne les lignes.
        (Method::Delete, ["boite", owner]) if is_hex_key(owner) => {
            let ask: Forget = body(request)?;
            if ask.rows.len() > MAX_FORGET {
                return Err(refused("Trop de messages d'un coup."));
            }
            let gone = m
                .store
                .lock()
                .map_err(|_| (500, "Erreur interne.".to_owned()))?
                .forget(owner, &ask.rows)
                .map_err(|_| (500, "Erreur interne.".to_owned()))?;
            Ok(json!({ "effaces": gone }))
        }
        (Method::Post, ["prive"]) => {
            let new: NewDirect = body_up_to(request, MAX_MESSAGE_BODY)?;
            let decode = |v: &str| hex::decode(v).map_err(|_| refused("Message invalide."));
            let (theirs, mine) = (decode(&new.for_recipient)?, decode(&new.for_sender)?);
            m.post_direct(&new.from, &new.to, &theirs, &mine)
                .map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Post, ["torrent"]) => {
            let ask: TorrentFile = body_up_to(request, MAX_MESSAGE_BODY)?;
            super::torrent_file::describe(&ask.data).map_err(refused)
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}
