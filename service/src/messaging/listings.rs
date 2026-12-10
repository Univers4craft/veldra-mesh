//! Listing rooms: a small discussion specific to each listing of the
//! catalog (quality, version, subtitles…).
//!
//! - A listing's room is the fingerprint of its torrent, or failing that
//!   the listing's identifier: the same target as ratings and reviews.
//! - Messages are those of the chat (signed by the author's identity,
//!   sealed from service to service, hence carried by Iroh like the rest),
//!   plain text only. They are kept on disk (500 per room, 180 days,
//!   50,000 in total) so that a discussion outlives the day.
//! - Each message carries a proof of work, tied to the message itself:
//!   it stays verifiable when the history goes through another service.
//! - A written message goes out right away to the online services that
//!   know the listing rooms; a service that opens a room also
//!   fetches its history from its peers.
//! - Mail coming from elsewhere is limited per hour, by origin and
//!   by author (see `quota`). A hidden author is no longer shown or kept.

use std::collections::HashMap;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use veldra_core::messaging::{is_hex_key, is_listing_room, ChatMessage};

use super::quota::Limits;
use super::store::Store;
use super::{now, Letter, Messaging};

/// Messages kept per room (the oldest go).
const KEEP_PER_ROOM: i64 = 500;
/// An older message is forgotten, and refused if it arrives.
pub const MAX_AGE: u64 = 180 * 24 * 3600;
/// All rooms combined.
const MAX_TOTAL: i64 = 50_000;
/// History sent to another service.
pub const BACKLOG: usize = 200;
/// Services notified of a new message, at most.
const MAX_NODES: usize = 200;
/// A room opened in the application is followed (history fetched from
/// peers) for this duration.
const WATCH_FOR: u64 = 30 * 60;

/// ≈ one million tries: a fraction of a second on a PC, at the time
/// of sending.
const WORK_BITS: u32 = if cfg!(test) { 6 } else { 20 };
/// Fingerprint prefix: changes with the proof format.
const WORK_DOMAIN: &[u8] = b"veldra-salon-fiche-v1";

/// Coming from other services, per hour: 300 messages per origin,
/// 30 per author (all rooms combined).
pub const LIMITS: Limits = Limits {
    per_source_letters: 300,
    per_source_bytes: 4 * 1024 * 1024,
    per_recipient_letters: 30,
    per_recipient_bytes: 512 * 1024,
};

/// Message of a listing room and its proof of work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListingChat {
    pub message: ChatMessage,
    pub nonce: u64,
}

fn work_seed(message: &ChatMessage) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(WORK_DOMAIN);
    h.update(message.id.as_bytes());
    h.update(b"\n");
    h.update(message.sig.as_bytes());
    h.finalize().into()
}

impl ListingChat {
    /// Does the proof of work (blocking: a fraction of a second).
    pub fn make(message: ChatMessage) -> Self {
        let nonce = veldra_core::work::mine(&work_seed(&message), WORK_BITS);
        Self { message, nonce }
    }

    /// Properly signed, from a listing room, not too old, with its proof.
    pub fn is_valid(&self, now: u64) -> bool {
        is_listing_room(&self.message.room)
            && now.saturating_sub(self.message.sent_at) <= MAX_AGE
            && self.message.is_valid(now)
            && veldra_core::work::check(&work_seed(&self.message), self.nonce, WORK_BITS)
    }
}

/// Person hidden by the user.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Hidden {
    pub user: String,
    pub pseudo: String,
    /// Time of the block: private messages received after it are refused.
    pub at: u64,
}

pub(super) fn init(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS salon_fiche (
            id TEXT PRIMARY KEY,
            room TEXT NOT NULL,
            author TEXT NOT NULL,
            sent_at INTEGER NOT NULL,
            json TEXT NOT NULL
        );
        CREATE INDEX IF NOT EXISTS salon_fiche_room ON salon_fiche (room, sent_at);
        CREATE INDEX IF NOT EXISTS salon_fiche_date ON salon_fiche (sent_at);
        CREATE TABLE IF NOT EXISTS masques (
            user TEXT PRIMARY KEY,
            pseudo TEXT NOT NULL,
            at INTEGER NOT NULL
        );",
    )
}

impl Store {
    fn listing_holds(&self, id: &str) -> rusqlite::Result<bool> {
        self.db
            .query_row("SELECT 1 FROM salon_fiche WHERE id = ?1", [id], |_| Ok(()))
            .optional()
            .map(|r| r.is_some())
    }

    /// Stores an already verified message; false if it was already there.
    fn listing_add(&self, chat: &ListingChat, now: u64) -> rusqlite::Result<bool> {
        let m = &chat.message;
        let json = serde_json::to_string(chat).unwrap_or_default();
        let added = self.db.execute(
            "INSERT OR IGNORE INTO salon_fiche (id, room, author, sent_at, json)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![m.id, m.room, m.from, m.sent_at as i64, json],
        )? > 0;
        if added {
            self.db.execute(
                "DELETE FROM salon_fiche WHERE room = ?1 AND id NOT IN
                    (SELECT id FROM salon_fiche WHERE room = ?1
                     ORDER BY sent_at DESC LIMIT ?2)",
                params![m.room, KEEP_PER_ROOM],
            )?;
            self.db.execute(
                "DELETE FROM salon_fiche WHERE sent_at < ?1 OR id NOT IN
                    (SELECT id FROM salon_fiche ORDER BY sent_at DESC LIMIT ?2)",
                params![now.saturating_sub(MAX_AGE) as i64, MAX_TOTAL],
            )?;
        }
        Ok(added && self.listing_holds(&m.id)?)
    }

    /// The last `limit` messages of a room, from oldest to newest.
    fn listing_recent(&self, room: &str, limit: usize) -> rusqlite::Result<Vec<ListingChat>> {
        let mut stmt = self.db.prepare(
            "SELECT json FROM (SELECT json, sent_at, rowid AS r FROM salon_fiche
                WHERE room = ?1 ORDER BY sent_at DESC, rowid DESC LIMIT ?2)
             ORDER BY sent_at, r",
        )?;
        let rows = stmt.query_map(params![room, limit as i64], |r| r.get::<_, String>(0))?;
        Ok(rows
            .filter_map(Result::ok)
            .filter_map(|json| serde_json::from_str(&json).ok())
            .collect())
    }

    fn hide(&self, user: &str, pseudo: &str, now: u64) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO masques (user, pseudo, at) VALUES (?1, ?2, ?3)",
            params![user, pseudo, now as i64],
        )?;
        // Their already kept messages go too.
        self.db
            .execute("DELETE FROM salon_fiche WHERE author = ?1", [user])?;
        Ok(())
    }

    fn unhide(&self, user: &str) -> rusqlite::Result<()> {
        self.db
            .execute("DELETE FROM masques WHERE user = ?1", [user])?;
        Ok(())
    }

    fn hidden(&self) -> rusqlite::Result<Vec<Hidden>> {
        let mut stmt = self
            .db
            .prepare("SELECT user, pseudo, at FROM masques ORDER BY at DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Hidden {
                user: r.get(0)?,
                pseudo: r.get(1)?,
                at: r.get::<_, i64>(2)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }
}

/// What the service keeps in memory for the listing rooms.
#[derive(Default)]
pub(super) struct ListingState {
    /// Rooms opened recently in the application (room → time).
    watched: HashMap<String, u64>,
    /// Services that know the listing rooms (node key → time).
    nodes: HashMap<String, u64>,
}

impl Messaging {
    /// Message written on this PC: proof of work, kept here, then sent
    /// to the online services that know the listing rooms.
    pub fn post_listing(&self, message: ChatMessage) -> Result<ListingChat, &'static str> {
        let now = now();
        if !is_listing_room(&message.room) || !message.is_valid(now) {
            return Err("Message invalide.");
        }
        let chat = ListingChat::make(message);
        let store = self.store.lock().map_err(|_| "Erreur interne.")?;
        store
            .listing_add(&chat, now)
            .map_err(|_| "Erreur interne.")?;
        let nodes = self.listing_nodes(now);
        let letter = Letter::ListingChat {
            chat: Box::new(chat.clone()),
        };
        let json = serde_json::to_string(&letter).map_err(|_| "Message invalide.")?;
        for node in nodes {
            let _ = store.enqueue(None, Some(&node), &json, now + super::CHAT_TTL);
        }
        drop(store);
        self.wake.notify_one();
        Ok(chat)
    }

    /// Message received from another service (`source`: its origin, for the
    /// quotas; `None` for a history requested by this service).
    pub(super) fn receive_listing(&self, chat: ListingChat, source: Option<&str>) -> bool {
        let now = now();
        if !chat.is_valid(now) {
            return false;
        }
        let Ok(store) = self.store.lock() else {
            return false;
        };
        let author = &chat.message.from;
        let known = store.listing_holds(&chat.message.id).unwrap_or(true);
        let hidden = store
            .hidden()
            .map(|h| h.iter().any(|h| &h.user == author))
            .unwrap_or(false);
        if known || hidden {
            return false;
        }
        if let Some(source) = source {
            let size = chat.message.text.len() + 512;
            let allowed = self
                .listing_quota
                .lock()
                .is_ok_and(|mut q| q.allow(source, author, size, now));
            if !allowed {
                return false;
            }
        }
        store.listing_add(&chat, now).unwrap_or(false)
    }

    /// Messages of a room for the application (without the hidden
    /// people). The room is then followed: its history is fetched
    /// from peers.
    pub fn listing_messages(&self, room: &str) -> Vec<ChatMessage> {
        if !is_listing_room(room) {
            return Vec::new();
        }
        let fresh = self.listings.lock().is_ok_and(|mut f| {
            let now = now();
            let before = f.watched.insert(room.to_owned(), now);
            before.is_none_or(|at| now.saturating_sub(at) > WATCH_FOR)
        });
        if fresh {
            self.exchange_now.notify_one();
        }
        let Ok(store) = self.store.lock() else {
            return Vec::new();
        };
        let hidden: Vec<String> = store
            .hidden()
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.user)
            .collect();
        store
            .listing_recent(room, KEEP_PER_ROOM as usize)
            .unwrap_or_default()
            .into_iter()
            .map(|c| c.message)
            .filter(|m| !hidden.contains(&m.from))
            .collect()
    }

    /// History of a room, for another service.
    pub(super) fn listing_backlog(&self, room: &str) -> Vec<ListingChat> {
        self.store
            .lock()
            .ok()
            .and_then(|s| s.listing_recent(room, BACKLOG).ok())
            .unwrap_or_default()
    }

    /// Rooms opened recently on this PC.
    pub(super) fn watched_listings(&self, now: u64) -> Vec<String> {
        self.listings
            .lock()
            .map(|mut f| {
                f.watched
                    .retain(|_, at| now.saturating_sub(*at) <= WATCH_FOR);
                f.watched.keys().cloned().collect()
            })
            .unwrap_or_default()
    }

    /// A service said it knows the listing rooms.
    pub(super) fn listing_node_seen(&self, node: &str, now: u64) {
        if let Ok(mut f) = self.listings.lock() {
            if f.nodes.len() >= 10_000 {
                f.nodes.retain(|_, at| now.saturating_sub(*at) <= 24 * 3600);
            }
            f.nodes.insert(node.to_owned(), now);
        }
    }

    /// Online services that know the listing rooms.
    fn listing_nodes(&self, _now: u64) -> Vec<String> {
        let online = self
            .directory
            .lock()
            .map(|d| d.online_remote_nodes())
            .unwrap_or_default();
        let Ok(f) = self.listings.lock() else {
            return Vec::new();
        };
        online
            .into_iter()
            .filter(|n| *n != self.node_hex && f.nodes.contains_key(n))
            .take(MAX_NODES)
            .collect()
    }

    /// Hides a person: their messages are no longer shown (language
    /// and listing rooms) or kept.
    pub fn hide(&self, user: &str, pseudo: &str) -> Result<(), &'static str> {
        if !is_hex_key(user) {
            return Err("Personne inconnue.");
        }
        let pseudo: String = pseudo
            .chars()
            .filter(|c| !c.is_control())
            .take(40)
            .collect();
        self.store
            .lock()
            .map_err(|_| "Erreur interne.")?
            .hide(user, &pseudo, now())
            .map_err(|_| "Erreur interne.")
    }

    pub fn unhide(&self, user: &str) -> Result<(), &'static str> {
        self.store
            .lock()
            .map_err(|_| "Erreur interne.")?
            .unhide(user)
            .map_err(|_| "Erreur interne.")
    }

    pub fn hidden(&self) -> Vec<Hidden> {
        self.store
            .lock()
            .ok()
            .and_then(|s| s.hidden().ok())
            .unwrap_or_default()
    }

    /// Keys of the hidden people.
    pub(super) fn hidden_users(&self) -> Vec<String> {
        self.hidden().into_iter().map(|h| h.user).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::Identity;

    fn chat(id: &Identity, room: &str, text: &str, at: u64) -> ListingChat {
        ListingChat::make(ChatMessage::new(id, "alice", room, text, None, at).unwrap())
    }

    #[test]
    fn proof_of_work_bound_to_the_message() {
        let alice = Identity::generate();
        let room = "ab".repeat(20);
        let c = chat(&alice, &room, "VOSTFR ?", now());
        assert!(c.is_valid(now()));
        // A message's proof does not serve for another.
        let other = chat(&alice, &room, "autre", now());
        assert_ne!(work_seed(&c.message), work_seed(&other.message));
        let mut moved = c.clone();
        moved.message.text = "changé".into();
        assert!(!moved.is_valid(now()));
        // A language room is not a listing room.
        assert!(!chat(&alice, "fr", "x", now()).is_valid(now()));
        // Too old.
        assert!(!chat(&alice, &room, "x", now() - MAX_AGE - 10).is_valid(now()));
    }

    #[test]
    fn quotas_per_author_and_hiding() {
        let m = Messaging::in_memory();
        let room = "cd".repeat(20);
        let (alice, bob) = (Identity::generate(), Identity::generate());
        let mut kept = 0;
        for n in 0..40 {
            kept += u32::from(m.receive_listing(
                chat(&alice, &room, &format!("n{n}"), now()),
                Some("1.2.3.0/24"),
            ));
        }
        assert_eq!(kept, LIMITS.per_recipient_letters);
        // Another author still gets through.
        let hello = chat(&bob, &room, "salut", now());
        assert!(m.receive_listing(hello.clone(), Some("1.2.3.0/24")));
        // Already kept: neither recounted nor duplicated.
        assert!(!m.receive_listing(hello, Some("1.2.3.0/24")));
        assert_eq!(m.listing_messages(&room).len(), 31);
        assert_eq!(m.watched_listings(now()), vec![room.clone()]);
        // Bob hidden: his messages disappear and do not come back.
        m.hide(&bob.public_key_hex(), "bob").unwrap();
        assert_eq!(m.listing_messages(&room).len(), 30);
        assert!(!m.receive_listing(chat(&bob, &room, "re", now()), None));
        assert_eq!(m.hidden().len(), 1);
        m.unhide(&bob.public_key_hex()).unwrap();
        assert!(m.receive_listing(chat(&bob, &room, "re", now()), None));
        // Without a valid proof: refused.
        let mut forged = chat(&bob, &room, "x", now());
        forged.nonce = forged.nonce.wrapping_add(1);
        while veldra_core::work::check(&work_seed(&forged.message), forged.nonce, WORK_BITS) {
            forged.nonce = forged.nonce.wrapping_add(1);
        }
        assert!(!m.receive_listing(forged, None));
    }

    #[test]
    fn bounded_room() {
        let store = Store::in_memory().unwrap();
        let alice = Identity::generate();
        let room = "ef".repeat(20);
        let base = now() - 10_000;
        for n in 0..(KEEP_PER_ROOM + 5) {
            let c = chat(&alice, &room, &format!("{n}"), base + n as u64);
            assert!(store.listing_add(&c, now()).unwrap());
        }
        let list = store.listing_recent(&room, 1000).unwrap();
        assert_eq!(list.len() as i64, KEEP_PER_ROOM);
        assert_eq!(list[0].message.text, "5");
        assert_eq!(
            store.listing_recent(&room, 3).unwrap()[2].message.text,
            "504"
        );
    }
}
