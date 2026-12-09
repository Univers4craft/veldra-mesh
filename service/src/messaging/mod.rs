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
//! - Un message privé déposé chez un autre service porte une preuve de
//!   travail (voir [`Work`]), faite en arrière-plan par le service de
//!   l'expéditeur et vérifiée avant les quotas : en envoyer en masse coûte du
//!   calcul, même en changeant d'adresse.
//!
//! - Chaque fiche du catalogue a aussi son salon (voir `fiches`) : texte
//!   seul, gardé sur le disque, chaque message avec sa preuve de travail.
//!
//! Voir `public` (routes entre services), `relay` (envois et relèves) et
//! `local` (API de l'application).

mod directory;
pub mod listings;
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
use veldra_core::messaging::{is_hex_key, is_room, ChatMessage, Presence};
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
        /// Preuve de travail, exigée d'un autre service (absente tant que
        /// le message n'a pas quitté ce PC).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        work: Option<Work>,
    },
    /// Message du salon d'une fiche, avec sa preuve de travail. Envoyé
    /// seulement aux services qui l'ont annoncé (voir `public::Presences`).
    #[serde(rename = "fiche_chat")]
    ListingChat {
        chat: Box<listings::ListingChat>,
    },
}

/// Bits à zéro exigés pour un message privé de 64 Kio au plus (≈ 16 millions
/// d'essais : une fraction de seconde à une seconde sur un PC), un de plus à
/// chaque doublement du poids (pièces jointes), jusqu'à `DIRECT_MAX_WORK_BITS`.
const DIRECT_WORK_BITS: u32 = if cfg!(test) { 8 } else { 24 };
const DIRECT_MAX_WORK_BITS: u32 = if cfg!(test) { 10 } else { 27 };
const DIRECT_WORK_FREE_BYTES: usize = 64 * 1024;
/// Préfixe de l'empreinte : change avec le format de la preuve de travail.
const DIRECT_WORK_DOMAIN: &[u8] = b"veldra-message-prive-v1";

/// Preuve de travail d'un message privé : sur le destinataire, l'enveloppe
/// et l'heure où elle a été faite (elle ne sert pas pour un autre message).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct Work {
    pub at: u64,
    pub nonce: u64,
}

impl Work {
    /// Fait la preuve (bloquant : de quelques dixièmes à quelques secondes).
    fn make(to: &str, sealed: &str, at: u64) -> Self {
        let nonce = veldra_core::work::mine(&work_seed(to, sealed, at), work_bits(sealed));
        Self { at, nonce }
    }

    /// Bonne preuve, ni datée dans le futur ni plus vieille qu'un message
    /// en attente.
    fn is_valid(&self, to: &str, sealed: &str, now: u64) -> bool {
        self.at <= now + 3600
            && now.saturating_sub(self.at) < DIRECT_TTL + 24 * 3600
            && veldra_core::work::check(
                &work_seed(to, sealed, self.at),
                self.nonce,
                work_bits(sealed),
            )
    }
}

fn work_bits(sealed_hex: &str) -> u32 {
    veldra_core::work::bits_for(
        sealed_hex.len() / 2,
        DIRECT_WORK_BITS,
        DIRECT_MAX_WORK_BITS,
        DIRECT_WORK_FREE_BYTES,
    )
}

fn work_seed(to: &str, sealed: &str, at: u64) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(DIRECT_WORK_DOMAIN);
    h.update(to.as_bytes());
    h.update(b"\n");
    h.update(sealed.as_bytes());
    h.update(at.to_le_bytes());
    h.finalize().into()
}

impl Letter {
    /// Message privé qui n'a pas encore sa preuve de travail.
    fn needs_work(&self) -> bool {
        matches!(self, Letter::Direct { work: None, .. })
    }
}

pub struct Messaging {
    node: BoxKey,
    node_hex: String,
    directory: Mutex<Directory>,
    rooms: Mutex<Rooms>,
    store: Mutex<Store>,
    /// Courrier privé reçu des autres services, par heure.
    quota: Mutex<quota::Quota>,
    /// Salons de fiche : venus d'ailleurs, à l'heure (voir `fiches::LIMITS`).
    listing_quota: Mutex<quota::Quota>,
    listings: Mutex<listings::ListingState>,
    /// Réveille la boucle d'envoi dès qu'une lettre attend.
    wake: tokio::sync::Notify,
    /// Réveille la relève chez les pairs (salon de fiche ouvert).
    exchange_now: tokio::sync::Notify,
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
            listing_quota: Mutex::new(quota::Quota::new(listings::LIMITS)),
            listings: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            exchange_now: tokio::sync::Notify::new(),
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
    /// plus les Veldra entendus sur le réseau local (voir `crate::lan`) et
    /// les alias des pairs joints par Iroh (voir `crate::quic`).
    fn may_call(&self, addr: std::net::SocketAddrV4) -> bool {
        let ip = *addr.ip();
        self.allow_local
            || veldra_core::network::is_public_ipv4(ip)
            || crate::lan::is_lan_peer(ip)
            || crate::quic::is_alias(addr)
    }

    pub fn node_hex(&self) -> &str {
        &self.node_hex
    }

    /// Utilisateurs d'autres PC en ligne en ce moment (présence récente) :
    /// les points de la page « Maillage », hors relais et hors ce PC.
    pub fn online_others(&self) -> u32 {
        self.directory
            .lock()
            .map(|d| d.online_remote() as u32)
            .unwrap_or(0)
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
            // Un salon de fiche passe par `FicheChat`, avec sa preuve.
            Letter::Chat { message } if !is_room(&message.room) => false,
            Letter::Chat { message } => self.rooms.lock().is_ok_and(|mut r| r.add(*message, now())),
            Letter::ListingChat { chat } => self.receive_listing(*chat, from),
            Letter::Direct { to, sealed, work } => {
                let local = self.directory.lock().is_ok_and(|d| d.is_local(&to));
                let Ok(raw) = hex::decode(&sealed) else {
                    return false;
                };
                if !local || raw.len() < seal::OVERHEAD {
                    return false;
                }
                if let Some(source) = from {
                    // Preuve de travail avant les quotas : sans elle, rien
                    // n'est compté ni gardé.
                    if !work.is_some_and(|w| w.is_valid(&to, &sealed, now())) {
                        return false;
                    }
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

    /// Message privé déjà gardé ici (renvoyé par un expéditeur qui n'a pas
    /// eu la réponse la première fois).
    fn holds(&self, letter: &Letter) -> bool {
        let Letter::Direct { to, sealed, .. } = letter else {
            return false;
        };
        let Ok(raw) = hex::decode(sealed) else {
            return false;
        };
        self.store
            .lock()
            .ok()
            .and_then(|s| s.holds(to, &raw).ok())
            .unwrap_or(false)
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
        if !message.is_valid(now) || !is_room(&message.room) {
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
            work: None,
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

    /// Fait la preuve de travail des messages privés en attente qui n'en ont
    /// pas encore (bloquant : à lancer hors de la boucle d'envoi).
    pub(super) fn stamp_pending(&self) {
        let pending = self
            .store
            .lock()
            .ok()
            .and_then(|s| s.all_pending(now()).ok())
            .unwrap_or_default();
        for p in pending {
            let Ok(Letter::Direct {
                to,
                sealed,
                work: None,
            }) = serde_json::from_str::<Letter>(&p.letter)
            else {
                continue;
            };
            let work = Some(Work::make(&to, &sealed, now()));
            let Ok(json) = serde_json::to_string(&Letter::Direct { to, sealed, work }) else {
                continue;
            };
            if let Ok(store) = self.store.lock() {
                let _ = store.set_letter(p.id, &json);
            }
        }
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
    fn private_message_between_two_accounts_on_same_pc() {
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
    fn presence_from_another_service_refused() {
        let m = Messaging::in_memory();
        let alice = Identity::generate();
        let p = Presence::new(&alice, "alice", "fr", &"ab".repeat(32), now());
        assert!(m.set_presence(p, true).is_err());
    }

    #[test]
    fn mail_for_an_unknown_is_ignored() {
        let m = Messaging::in_memory();
        let letter = Letter::Direct {
            to: "ab".repeat(32),
            sealed: "00".repeat(100),
            work: None,
        };
        assert!(!m.receive(letter));
    }

    #[test]
    fn message_from_another_service_without_proof_of_work_refused() {
        let m = Messaging::in_memory();
        let bob = Identity::generate();
        sign_in(&m, &bob, "bob");
        let to = bob.public_key_hex();
        let letter = |n: u8, work: Option<Work>| Letter::Direct {
            to: to.clone(),
            sealed: format!("{n:02x}").repeat(seal::OVERHEAD + 8),
            work,
        };
        let worked = |n: u8| {
            let Letter::Direct { sealed, .. } = letter(n, None) else {
                unreachable!()
            };
            letter(n, Some(Work::make(&to, &sealed, now())))
        };
        // Sans preuve, ou une preuve faite pour un autre message : refusé,
        // et rien n'est compté (le quota de 300 par heure n'est pas entamé).
        for n in 0..400u16 {
            assert!(!m.receive_from(letter((n % 256) as u8, None), Some("1.2.3.0/24")));
        }
        // Les tests n'exigent que 8 bits : une preuve sur 256 vaut aussi
        // pour un autre message par hasard. On prend une qui ne vaut pas.
        let (Letter::Direct { sealed: one, .. }, Letter::Direct { sealed: two, .. }) =
            (letter(1, None), letter(2, None))
        else {
            unreachable!()
        };
        let work = (0..64)
            .map(|k| Work::make(&to, &one, now() - k))
            .find(|w| !w.is_valid(&to, &two, now()));
        assert!(work.is_some());
        assert!(!m.receive_from(letter(2, work), Some("1.2.3.0/24")));
        // Preuve trop vieille.
        let Letter::Direct { sealed, .. } = letter(3, None) else {
            unreachable!()
        };
        let old = Work::make(&to, &sealed, now() - DIRECT_TTL - 2 * 24 * 3600);
        assert!(!m.receive_from(letter(3, Some(old)), Some("1.2.3.0/24")));
        // Avec sa preuve : gardé.
        assert!(m.receive_from(worked(4), Some("1.2.3.0/24")));
        // Écrit sur ce PC : pas de preuve demandée.
        assert!(m.receive(letter(5, None)));
    }

    #[test]
    fn proof_of_work_done_for_pending_mail() {
        let m = Messaging::in_memory();
        let alice = Identity::generate();
        sign_in(&m, &alice, "alice");
        let bob = Identity::generate();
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
        let letter = |m: &Messaging| -> Letter {
            let pending = m.store.lock().unwrap().all_pending(now()).unwrap();
            serde_json::from_str(&pending[0].letter).unwrap()
        };
        assert!(letter(&m).needs_work());
        m.stamp_pending();
        let Letter::Direct { to, sealed, work } = letter(&m) else {
            unreachable!()
        };
        assert!(work.unwrap().is_valid(&to, &sealed, now()));
    }

    #[test]
    fn envelope_between_services() {
        let a = Messaging::in_memory();
        let b = Messaging::in_memory();
        let sealed = a.seal_for(b.node_hex(), &vec![1, 2, 3]).unwrap();
        assert_eq!(b.open_from::<Vec<u8>>(&sealed), Some(vec![1, 2, 3]));
        assert_eq!(a.open_from::<Vec<u8>>(&sealed), None);
    }
}
