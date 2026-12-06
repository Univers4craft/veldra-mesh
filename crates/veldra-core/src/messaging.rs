//! Messagerie entre utilisateurs : présence, chat par langue, messages privés.
//!
//! Tout est signé par l'identité Ed25519 de l'auteur : personne ne peut écrire
//! sous le nom d'un autre. Les messages privés sont en plus scellés pour la
//! clé du destinataire (voir `seal`) : seul lui peut les lire, ni les autres
//! services ni le sien. Les messages du chat voyagent scellés de service à
//! service : seuls les participants du salon les lisent.

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};

pub use crate::attachment::Attachment;
use crate::identity::{verify_hex, Identity};
use crate::seal::{self, box_public_of_identity};

/// Longueur maximale d'un message, en caractères.
pub const MAX_TEXT: usize = 2000;
/// Une présence vaut une semaine ; l'application la renouvelle bien avant.
pub const PRESENCE_TTL: u64 = 7 * 24 * 3600;
/// Décalage d'horloge toléré pour un message qui viendrait « du futur ».
const CLOCK_SKEW: u64 = 10 * 60;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MessageError {
    #[error("Le message est vide.")]
    Empty,
    #[error("Le message dépasse {MAX_TEXT} caractères.")]
    TooLong,
    #[error("Destinataire inconnu.")]
    BadRecipient,
    #[error("Message invalide.")]
    Invalid,
}

/// « Je suis joignable sur tel service » : annoncée aux autres utilisateurs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    /// Clé publique d'identité (hexadécimal).
    pub user: String,
    pub pseudo: String,
    /// Salon de discussion (« fr », « en »…).
    pub room: String,
    /// Clé X25519 du service qui reçoit le courrier de cet utilisateur.
    pub node: String,
    pub expires: u64,
    pub sig: String,
}

impl Presence {
    pub fn new(identity: &Identity, pseudo: &str, room: &str, node: &str, now: u64) -> Self {
        let mut p = Self {
            user: identity.public_key_hex(),
            pseudo: pseudo.to_owned(),
            room: room.to_owned(),
            node: node.to_owned(),
            expires: now + PRESENCE_TTL,
            sig: String::new(),
        };
        p.sig = hex::encode(identity.sign(&p.signed_bytes()).to_bytes());
        p
    }

    fn signed_bytes(&self) -> Vec<u8> {
        signed(
            "presence",
            &(
                &self.user,
                &self.pseudo,
                &self.room,
                &self.node,
                self.expires,
            ),
        )
    }

    pub fn is_valid(&self, now: u64) -> bool {
        self.expires > now
            && self.expires <= now + PRESENCE_TTL + CLOCK_SKEW
            && crate::pseudo::validate(&self.pseudo).is_ok()
            && is_room(&self.room)
            && is_hex_key(&self.node)
            && verify_hex(&self.user, &self.signed_bytes(), &self.sig)
    }
}

/// Message du salon public d'une langue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub room: String,
    pub from: String,
    pub pseudo: String,
    pub text: String,
    pub sent_at: u64,
    /// Message auquel on répond.
    #[serde(default)]
    pub reply_to: Option<String>,
    /// Fichier .torrent ou image joint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
    pub sig: String,
}

impl ChatMessage {
    pub fn new(
        identity: &Identity,
        pseudo: &str,
        room: &str,
        text: &str,
        reply_to: Option<String>,
        now: u64,
    ) -> Result<Self, MessageError> {
        Self::with_attachment(identity, pseudo, room, text, reply_to, None, now)
    }

    pub fn with_attachment(
        identity: &Identity,
        pseudo: &str,
        room: &str,
        text: &str,
        reply_to: Option<String>,
        attachment: Option<Attachment>,
        now: u64,
    ) -> Result<Self, MessageError> {
        let text = clean_text(text, attachment.as_ref())?;
        if !room_accepts(room, attachment.as_ref())
            || reply_to.as_deref().is_some_and(|r| !is_id(r))
        {
            return Err(MessageError::Invalid);
        }
        let mut m = Self {
            id: new_id(),
            room: room.to_owned(),
            from: identity.public_key_hex(),
            pseudo: pseudo.to_owned(),
            text,
            sent_at: now,
            reply_to,
            attachment,
            sig: String::new(),
        };
        m.sig = hex::encode(identity.sign(&m.signed_bytes()).to_bytes());
        Ok(m)
    }

    fn signed_bytes(&self) -> Vec<u8> {
        signed(
            "chat",
            &(
                &self.id,
                &self.room,
                &self.from,
                &self.pseudo,
                &self.text,
                self.sent_at,
                &self.reply_to,
                self.attachment.as_ref().map(Attachment::signed),
            ),
        )
    }

    pub fn is_valid(&self, now: u64) -> bool {
        is_id(&self.id)
            && room_accepts(&self.room, self.attachment.as_ref())
            && self.reply_to.as_deref().map_or(true, is_id)
            && crate::pseudo::validate(&self.pseudo).is_ok()
            && text_ok(&self.text, self.attachment.as_ref())
            && self.sent_at <= now + CLOCK_SKEW
            && verify_hex(&self.from, &self.signed_bytes(), &self.sig)
    }
}

/// Message privé, une fois ouvert.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DirectMessage {
    pub id: String,
    pub from: String,
    pub pseudo: String,
    pub to: String,
    pub text: String,
    pub sent_at: u64,
    #[serde(default)]
    pub reply_to: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attachment: Option<Attachment>,
    pub sig: String,
}

/// Un message privé prêt à partir : un exemplaire pour le destinataire, un
/// pour l'expéditeur (son historique), chacun lisible par son seul titulaire.
pub struct SealedDirect {
    pub for_recipient: Vec<u8>,
    pub for_sender: Vec<u8>,
}

impl DirectMessage {
    pub fn new(
        identity: &Identity,
        pseudo: &str,
        to: &str,
        text: &str,
        reply_to: Option<String>,
        now: u64,
    ) -> Result<Self, MessageError> {
        Self::with_attachment(identity, pseudo, to, text, reply_to, None, now)
    }

    pub fn with_attachment(
        identity: &Identity,
        pseudo: &str,
        to: &str,
        text: &str,
        reply_to: Option<String>,
        attachment: Option<Attachment>,
        now: u64,
    ) -> Result<Self, MessageError> {
        let text = clean_text(text, attachment.as_ref())?;
        if box_public_of_identity(to).is_none() || to == identity.public_key_hex() {
            return Err(MessageError::BadRecipient);
        }
        if reply_to.as_deref().is_some_and(|r| !is_id(r)) {
            return Err(MessageError::Invalid);
        }
        let mut m = Self {
            id: new_id(),
            from: identity.public_key_hex(),
            pseudo: pseudo.to_owned(),
            to: to.to_owned(),
            text,
            sent_at: now,
            reply_to,
            attachment,
            sig: String::new(),
        };
        m.sig = hex::encode(identity.sign(&m.signed_bytes()).to_bytes());
        Ok(m)
    }

    fn signed_bytes(&self) -> Vec<u8> {
        signed(
            "direct",
            &(
                &self.id,
                &self.from,
                &self.pseudo,
                &self.to,
                &self.text,
                self.sent_at,
                &self.reply_to,
                self.attachment.as_ref().map(Attachment::signed),
            ),
        )
    }

    pub fn seal(&self) -> Result<SealedDirect, MessageError> {
        let plain = serde_json::to_vec(self).map_err(|_| MessageError::Invalid)?;
        let to = box_public_of_identity(&self.to).ok_or(MessageError::BadRecipient)?;
        let me = box_public_of_identity(&self.from).ok_or(MessageError::Invalid)?;
        Ok(SealedDirect {
            for_recipient: seal::seal(&to, &plain).ok_or(MessageError::BadRecipient)?,
            for_sender: seal::seal(&me, &plain).ok_or(MessageError::Invalid)?,
        })
    }

    /// Ouvre un exemplaire avec l'identité de son titulaire, et vérifie qu'il
    /// est bien signé par son auteur et qu'il concerne ce titulaire.
    pub fn open(identity: &Identity, sealed: &[u8]) -> Option<Self> {
        Self::open_with(&identity.box_key(), &identity.public_key_hex(), sealed)
    }

    /// Comme `open`, avec la clé de chiffrement et la clé publique du titulaire.
    pub fn open_with(key: &crate::seal::BoxKey, me: &str, sealed: &[u8]) -> Option<Self> {
        let plain = key.open(sealed)?;
        let m: Self = serde_json::from_slice(&plain).ok()?;
        let ok = (m.to == me || m.from == me)
            && is_id(&m.id)
            && m.reply_to.as_deref().map_or(true, is_id)
            && text_ok(&m.text, m.attachment.as_ref())
            && verify_hex(&m.from, &m.signed_bytes(), &m.sig);
        ok.then_some(m)
    }
}

/// « fr », « en », « pt » : le salon est la langue, sans le pays.
pub fn is_room(room: &str) -> bool {
    (2..=3).contains(&room.len()) && room.bytes().all(|b| b.is_ascii_lowercase())
}

/// Salon d'une fiche du catalogue : l'empreinte de son torrent (40
/// caractères hexadécimaux, en minuscules) ou, pour une fiche sans torrent,
/// son identifiant (32 caractères). Même cible que les notes et avis.
pub fn is_fiche_room(room: &str) -> bool {
    matches!(room.len(), 32 | 40) && room.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Salon de langue (pièces jointes permises) ou salon de fiche (texte seul :
/// ses messages sont gardés longtemps, chez tout le monde).
fn room_accepts(room: &str, attachment: Option<&Attachment>) -> bool {
    is_room(room) || (is_fiche_room(room) && attachment.is_none())
}

pub fn is_hex_key(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn is_id(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|b| b.is_ascii_hexdigit())
}

fn new_id() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

/// Le texte peut être vide s'il y a une pièce jointe ; elle doit être valide.
fn clean_text(text: &str, attachment: Option<&Attachment>) -> Result<String, MessageError> {
    let text = text.trim();
    if attachment.is_some_and(|a| !a.is_valid()) {
        return Err(MessageError::Invalid);
    }
    if text.is_empty() && attachment.is_none() {
        return Err(MessageError::Empty);
    }
    if text.chars().count() > MAX_TEXT {
        return Err(MessageError::TooLong);
    }
    Ok(text.to_owned())
}

fn text_ok(text: &str, attachment: Option<&Attachment>) -> bool {
    (attachment.is_some() || !text.trim().is_empty())
        && text.chars().count() <= MAX_TEXT
        && attachment.map_or(true, Attachment::is_valid)
}

/// Octets signés : un préfixe propre à chaque sorte de message (une
/// signature de chat ne vaut pas pour un message privé), puis les champs.
fn signed<T: Serialize>(kind: &str, fields: &T) -> Vec<u8> {
    let mut out = format!("veldra-mesh:{kind}:v1\0").into_bytes();
    out.extend(serde_json::to_vec(fields).unwrap_or_default());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    #[test]
    fn presence_signee() {
        let alice = Identity::generate();
        let node = "ab".repeat(32);
        let p = Presence::new(&alice, "alice", "fr", &node, NOW);
        assert!(p.is_valid(NOW));
        assert!(!p.is_valid(NOW + PRESENCE_TTL + 1));
        let mut forged = p.clone();
        forged.node = "cd".repeat(32);
        assert!(!forged.is_valid(NOW));
    }

    #[test]
    fn chat_signe_et_infalsifiable() {
        let alice = Identity::generate();
        let m = ChatMessage::new(&alice, "alice", "fr", "  salut  ", None, NOW).unwrap();
        assert_eq!(m.text, "salut");
        assert!(m.is_valid(NOW));
        let mut forged = m.clone();
        forged.pseudo = "bob".into();
        assert!(!forged.is_valid(NOW));
        let mut moved = m.clone();
        moved.room = "en".into();
        assert!(!moved.is_valid(NOW));
    }

    #[test]
    fn salon_de_fiche_texte_seul() {
        let alice = Identity::generate();
        let torrent = "ab".repeat(20);
        let m = ChatMessage::new(&alice, "alice", &torrent, "sous-titres ?", None, NOW).unwrap();
        assert!(m.is_valid(NOW));
        assert!(ChatMessage::new(&alice, "alice", &"0".repeat(32), "ok", None, NOW).is_ok());
        assert!(ChatMessage::new(&alice, "alice", &"AB".repeat(20), "x", None, NOW).is_err());
        assert!(ChatMessage::new(&alice, "alice", &"a".repeat(33), "x", None, NOW).is_err());
        let file = Attachment::new(
            "x.torrent",
            "application/x-bittorrent",
            b"d4:infod4:name1:xee",
        )
        .unwrap();
        assert_eq!(
            ChatMessage::with_attachment(&alice, "alice", &torrent, "", None, Some(file), NOW),
            Err(MessageError::Invalid)
        );
        assert!(is_fiche_room(&torrent) && !is_room(&torrent));
    }

    #[test]
    fn chat_refuse_vide_et_trop_long() {
        let alice = Identity::generate();
        assert_eq!(
            ChatMessage::new(&alice, "alice", "fr", "   ", None, NOW),
            Err(MessageError::Empty)
        );
        let long = "é".repeat(MAX_TEXT + 1);
        assert_eq!(
            ChatMessage::new(&alice, "alice", "fr", &long, None, NOW),
            Err(MessageError::TooLong)
        );
    }

    #[test]
    fn message_prive_lisible_par_les_deux_seuls() {
        let alice = Identity::generate();
        let bob = Identity::generate();
        let eve = Identity::generate();
        let m = DirectMessage::new(&alice, "alice", &bob.public_key_hex(), "coucou", None, NOW)
            .unwrap();
        let sealed = m.seal().unwrap();
        assert_eq!(
            DirectMessage::open(&bob, &sealed.for_recipient),
            Some(m.clone())
        );
        assert_eq!(DirectMessage::open(&alice, &sealed.for_sender), Some(m));
        assert!(DirectMessage::open(&eve, &sealed.for_recipient).is_none());
        assert!(DirectMessage::open(&alice, &sealed.for_recipient).is_none());
    }

    #[test]
    fn message_prive_falsifie_refuse() {
        let alice = Identity::generate();
        let bob = Identity::generate();
        let mallory = Identity::generate();
        // Mallory signe un message en se faisant passer pour Alice.
        let mut m =
            DirectMessage::new(&mallory, "alice", &bob.public_key_hex(), "x", None, NOW).unwrap();
        m.from = alice.public_key_hex();
        let plain = serde_json::to_vec(&m).unwrap();
        let sealed = seal::seal(&bob.box_key().public(), &plain).unwrap();
        assert!(DirectMessage::open(&bob, &sealed).is_none());
    }

    #[test]
    fn piece_jointe_signee_et_retirable() {
        let alice = Identity::generate();
        let bob = Identity::generate();
        let torrent = b"d4:infod4:name1:xee";
        let a = Attachment::new("x.torrent", "application/x-bittorrent", torrent).unwrap();
        let m = ChatMessage::with_attachment(&alice, "alice", "fr", "", None, Some(a.clone()), NOW)
            .unwrap();
        assert!(m.is_valid(NOW));
        let mut light = m.clone();
        light.attachment.as_mut().unwrap().data = None;
        assert!(light.is_valid(NOW));
        let mut swapped = m.clone();
        swapped.attachment.as_mut().unwrap().name = "autre.torrent".into();
        assert!(!swapped.is_valid(NOW));
        let dm = DirectMessage::with_attachment(
            &alice,
            "alice",
            &bob.public_key_hex(),
            "tiens",
            None,
            Some(a),
            NOW,
        )
        .unwrap();
        let opened = DirectMessage::open(&bob, &dm.seal().unwrap().for_recipient).unwrap();
        assert_eq!(opened.attachment.unwrap().bytes().unwrap(), torrent);
    }

    #[test]
    fn pas_de_message_a_soi_meme() {
        let alice = Identity::generate();
        assert_eq!(
            DirectMessage::new(&alice, "alice", &alice.public_key_hex(), "x", None, NOW),
            Err(MessageError::BadRecipient)
        );
    }
}
