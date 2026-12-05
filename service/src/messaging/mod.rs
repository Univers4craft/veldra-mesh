//! Messagerie : chat par langue et messages privés, entre services Veldra.
//!
//! - Chaque service a une clé de nœud X25519 (`node-key`). Tout ce qui passe
//!   d'un service à l'autre est scellé pour la clé du service destinataire :
//!   le réseau ne voit que des octets chiffrés.
//! - Les messages privés sont en plus scellés, par l'application, pour la clé
//!   d'identité du destinataire : son service les range sans pouvoir les lire.
//! - Le chat est gardé en mémoire seulement (300 messages par salon, 24 h).
//! - Le courrier privé venu d'ailleurs est limité par provenance (bloc /24
//!   du service qui l'apporte) et par destinataire, à l'heure (voir
//!   `quota`) ; les boîtes ont un plafond chacune et un plafond commun
//!   (voir `store`).
//!
//! Voir `public` (routes entre services), `relay` (envois et relèves) et
//! `local` (API de l'application).

mod directory;
pub mod local;
pub mod public;
pub mod quota;
mod relay;
mod rooms;
mod store;
mod torrent_file;

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use veldra_core::messaging::{is_hex_key, ChatMessage, Presence};
use veldra_core::seal::{self, BoxKey};

use directory::{Directory, Route};
use rooms::Rooms;
use store::Store;

pub use relay::start;

/// Un message privé attend son destinataire jusqu'à 30 jours.
const DIRECT_TTL: u64 = 30 * 24 * 3600;
/// Un message du chat qui n'a pas pu partir en 15 minutes est abandonné.
const CHAT_TTL: u64 = 15 * 60;

/// Ce qu'un service envoie à un autre, une fois l'enveloppe ouverte.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Letter {
    Chat {
        message: Box<ChatMessage>,
    },
    /// Message privé, scellé pour l'utilisateur `to` (hexadécimal).
    Direct {
        to: String,
        sealed: String,
    },
}

pub struct Messaging {
    node: BoxKey,
    node_hex: String,
    directory: Mutex<Directory>,
    rooms: Mutex<Rooms>,
    store: Mutex<Store>,
    /// Courrier privé reçu des autres services, par heure.
    quota: Mutex<quota::Quota>,
    /// Réveille la boucle d'envoi dès qu'une lettre attend.
    wake: tokio::sync::Notify,
    /// Tests seulement : autorise les adresses locales (127.0.0.1).
    allow_local: bool,
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

impl Messaging {
    pub fn open(node_key: &Path, database: &Path) -> std::io::Result<Arc<Self>> {
        let node = veldra_core::identity::load_or_create(node_key)?.box_key();
        let store = Store::open(database).map_err(std::io::Error::other)?;
        Ok(Arc::new(Self::with(node, store)))
    }

    fn with(node: BoxKey, store: Store) -> Self {
        Self {
            node_hex: node.public_hex(),
            node,
            directory: Mutex::default(),
            rooms: Mutex::default(),
            store: Mutex::new(store),
            quota: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            allow_local: false,
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Arc<Self> {
        let mut m = Self::with(BoxKey::generate(), Store::in_memory().unwrap());
        m.allow_local = true;
        Arc::new(m)
    }

    /// Seules les adresses publiques sont appelées (voir `is_public_ipv4`),
    /// plus les Veldra entendus sur le réseau local (voir `crate::lan`).
    fn may_call(&self, ip: std::net::Ipv4Addr) -> bool {
        self.allow_local || veldra_core::network::is_public_ipv4(ip) || crate::lan::is_lan_peer(ip)
    }

    pub fn node_hex(&self) -> &str {
        &self.node_hex
    }

    /// Scelle des données pour un autre service.
    fn seal_for(&self, node: &str, value: &impl Serialize) -> Option<String> {
        let key = seal::decode_public(node)?;
        let plain = serde_json::to_vec(value).ok()?;
        seal::seal(&key, &plain).map(hex::encode)
    }

    /// Ouvre ce qu'un autre service a scellé pour nous.
    fn open_from<T: serde::de::DeserializeOwned>(&self, sealed_hex: &str) -> Option<T> {
        let raw = hex::decode(sealed_hex).ok()?;
        serde_json::from_slice(&self.node.open(&raw)?).ok()
    }

    /// Lettre écrite sur ce PC, pour un utilisateur de ce PC.
    fn receive(&self, letter: Letter) -> bool {
        self.receive_from(letter, None)
    }

    /// Lettre reçue d'un autre service (`from` : sa provenance, voir
    /// `quota::source_of`), ou de ce PC (`None`).
    fn receive_from(&self, letter: Letter, from: Option<&str>) -> bool {
        match letter {
            Letter::Chat { message } => self.rooms.lock().is_ok_and(|mut r| r.add(*message, now())),
            Letter::Direct { to, sealed } => {
                let local = self.directory.lock().is_ok_and(|d| d.is_local(&to));
                let Ok(raw) = hex::decode(&sealed) else {
                    return false;
                };
                if !local || raw.len() < seal::OVERHEAD {
                    return false;
                }
                if let Some(source) = from {
                    let allowed = self
                        .quota
                        .lock()
                        .is_ok_and(|mut q| q.allow(source, &to, raw.len(), now()));
                    if !allowed {
                        return false;
                    }
                }
                self.deposit(&to, &raw)
            }
        }
    }

    fn deposit(&self, owner: &str, sealed: &[u8]) -> bool {
        self.store
            .lock()
            .ok()
            .and_then(|s| s.deposit(owner, sealed).ok())
            .unwrap_or(false)
    }

    /// Message du chat écrit sur ce PC : gardé ici et envoyé aux autres
    /// services où quelqu'un est en ligne dans ce salon.
    pub fn post_chat(&self, message: ChatMessage) -> Result<(), &'static str> {
        let now = now();
        if !message.is_valid(now) {
            return Err("Message invalide.");
        }
        let nodes = self
            .directory
            .lock()
            .map(|d| d.remote_nodes_in(&message.room))
            .unwrap_or_default();
        let letter = Letter::Chat {
            message: Box::new(message),
        };
        let json = serde_json::to_string(&letter).map_err(|_| "Message invalide.")?;
        if let Letter::Chat { message } = letter {
            self.rooms
                .lock()
                .map_err(|_| "Erreur interne.")?
                .add(*message, now);
        }
        let store = self.store.lock().map_err(|_| "Erreur interne.")?;
        for node in nodes.iter().filter(|n| *n != &self.node_hex) {
            let _ = store.enqueue(None, Some(node), &json, now + CHAT_TTL);
        }
        drop(store);
        self.wake.notify_one();
        Ok(())
    }

    /// Message privé écrit sur ce PC : l'exemplaire de l'expéditeur va dans
    /// sa boîte, celui du destinataire dans la sienne (même PC) ou part.
    pub fn post_direct(
        &self,
        from: &str,
        to: &str,
        for_recipient: &[u8],
        for_sender: &[u8],
    ) -> Result<(), &'static str> {
        let local_sender = self.directory.lock().is_ok_and(|d| d.is_local(from));
        if !local_sender {
            return Err("Vous n'êtes pas connecté à la messagerie.");
        }
        if !is_hex_key(to) || for_recipient.len() < seal::OVERHEAD {
            return Err("Destinataire inconnu.");
        }
        self.deposit(from, for_sender);
        let letter = Letter::Direct {
            to: to.to_owned(),
            sealed: hex::encode(for_recipient),
        };
        if self.directory.lock().is_ok_and(|d| d.is_local(to)) {
            self.receive(letter);
            return Ok(());
        }
        let json = serde_json::to_string(&letter).map_err(|_| "Erreur interne.")?;
        self.store
            .lock()
            .map_err(|_| "Erreur interne.")?
            .enqueue(Some(to), None, &json, now() + DIRECT_TTL)
            .map_err(|_| "Erreur interne.")?;
        self.wake.notify_one();
        Ok(())
    }

    /// Inscription d'un utilisateur de ce PC (signe de vie de l'application).
    pub fn set_presence(&self, presence: Presence, online: bool) -> Result<(), &'static str> {
        let now = now();
        if presence.node != self.node_hex || !presence.is_valid(now) {
            return Err("Présence invalide.");
        }
        self.directory
            .lock()
            .map_err(|_| "Erreur interne.")?
            .set_local(presence, online, now);
        // Du courrier attendait peut-être cet utilisateur.
        self.wake.notify_one();
        Ok(())
    }

    /// Service destinataire d'une lettre en attente.
    fn node_for(&self, pending: &store::Pending) -> Option<String> {
        match (&pending.to_node, &pending.to_user) {
            (Some(node), _) => Some(node.clone()),
            (None, Some(user)) => self.directory.lock().ok()?.node_of(user).map(|(n, _)| n),
            _ => None,
        }
    }

    fn route_for(&self, pending: &store::Pending) -> Option<(String, Route)> {
        let node = self.node_for(pending)?;
        let route = self.directory.lock().ok()?.route_of_node(&node)?;
        Some((node, route))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::messaging::DirectMessage;
    use veldra_core::Identity;

    fn sign_in(m: &Messaging, id: &Identity, pseudo: &str) {
        let p = Presence::new(id, pseudo, "fr", m.node_hex(), now());
        m.set_presence(p, true).unwrap();
    }

    #[test]
    fn message_prive_entre_deux_comptes_du_meme_pc() {
        let m = Messaging::in_memory();
        let (alice, bob) = (Identity::generate(), Identity::generate());
        sign_in(&m, &alice, "alice");
        sign_in(&m, &bob, "bob");
        let dm = DirectMessage::new(&alice, "alice", &bob.public_key_hex(), "salut", None, now())
            .unwrap();
        let sealed = dm.seal().unwrap();
        m.post_direct(
            &alice.public_key_hex(),
            &bob.public_key_hex(),
            &sealed.for_recipient,
            &sealed.for_sender,
        )
        .unwrap();
        let store = m.store.lock().unwrap();
        let inbox = store.mailbox(&bob.public_key_hex(), 0).unwrap();
        let raw = hex::decode(&inbox[0].sealed).unwrap();
        assert_eq!(DirectMessage::open(&bob, &raw).unwrap().text, "salut");
        assert_eq!(store.mailbox(&alice.public_key_hex(), 0).unwrap().len(), 1);
    }

    #[test]
    fn presence_d_un_autre_service_refusee() {
        let m = Messaging::in_memory();
        let alice = Identity::generate();
        let p = Presence::new(&alice, "alice", "fr", &"ab".repeat(32), now());
        assert!(m.set_presence(p, true).is_err());
    }

    #[test]
    fn courrier_pour_un_inconnu_ignore() {
        let m = Messaging::in_memory();
        let letter = Letter::Direct {
            to: "ab".repeat(32),
            sealed: "00".repeat(100),
        };
        assert!(!m.receive(letter));
    }

    #[test]
    fn enveloppe_entre_services() {
        let a = Messaging::in_memory();
        let b = Messaging::in_memory();
        let sealed = a.seal_for(b.node_hex(), &vec![1, 2, 3]).unwrap();
        assert_eq!(b.open_from::<Vec<u8>>(&sealed), Some(vec![1, 2, 3]));
        assert_eq!(a.open_from::<Vec<u8>>(&sealed), None);
    }
}
