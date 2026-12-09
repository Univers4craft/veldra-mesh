//! Routes de messagerie du serveur public (celui des fiches, port 47812).
//!
//! Tout ce qui sort est scellé pour le service qui le demande, sauf les
//! présences, qui sont publiques par nature (pseudo, salon et clés publiques,
//! signés par chaque utilisateur).

use std::io::Read;
use std::net::{SocketAddr, SocketAddrV4};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::{Header, Method, Request, Response};
use veldra_core::messaging::{is_hex_key, is_listing_room, is_room, Presence};

use super::{now, Letter, Messaging};

/// Une lettre peut porter une pièce jointe (500 Ko au plus, encodée deux fois).
const MAX_BODY: u64 = 4 * 1024 * 1024;
/// Pas plus d'utilisateurs annoncés par un même service.
pub const MAX_USERS: usize = 32;

#[derive(Serialize, Deserialize)]
pub struct Announced {
    pub presence: Presence,
    pub online: bool,
}

/// Présences d'un service : celles qu'il donne, et celles qu'il envoie aux
/// autres (avec son port, pour être joint même s'il n'est pas au rendez-vous).
#[derive(Serialize, Deserialize)]
pub struct Presences {
    pub node: String,
    #[serde(default)]
    pub port: u16,
    pub users: Vec<Announced>,
    /// Ce service connaît les salons de fiche (les anciennes versions ne
    /// l'envoient pas : elles ne reçoivent pas ces messages).
    #[serde(default)]
    #[serde(rename = "fiches")]
    pub listings: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Envelope {
    pub sealed: String,
}

type Reply = Response<std::io::Cursor<Vec<u8>>>;

/// Répond à une route de messagerie ; `None` si la route n'en est pas une.
pub fn handle(m: &Messaging, request: &mut Request) -> Option<Reply> {
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let method = request.method().clone();
    let reply = match (method, path) {
        (Method::Get, "/v1/presence") => Ok(json!(m.presences(0))),
        (Method::Post, "/v1/presence") => announce(m, request),
        // Veille des disques : rien n'est écrit pendant le repos. Le courrier
        // non acquitté reste chez l'expéditeur, qui réessaie plus tard.
        (Method::Post, "/v1/courrier") if crate::disk_sleep::resting() => Err(()),
        (Method::Post, "/v1/courrier") => {
            let from = crate::quic::provenance(request.remote_addr());
            body::<Envelope>(request)
                .and_then(|e| m.open_from::<Letter>(&e.sealed).ok_or(()))
                .and_then(|letter| {
                    // Un message privé refusé (sans preuve de travail valide,
                    // quota, destinataire qui n'est pas ici) n'est pas
                    // acquitté : l'expéditeur le garde et réessaie, au lieu
                    // de le croire livré et de l'effacer. Un message déjà
                    // gardé ici est acquitté, sinon il serait renvoyé en boucle.
                    let direct = matches!(letter, Letter::Direct { .. });
                    let held = m.holds(&letter);
                    if m.receive_from(letter, Some(&from)) || !direct || held {
                        Ok(json!({}))
                    } else {
                        Err(())
                    }
                })
        }
        (Method::Get, "/v1/attente") => match param(query, "noeud").filter(|n| is_hex_key(n)) {
            Some(node) => match pickup_proof(m, &node, query) {
                Proof::Invalid => Err(()),
                proof => m
                    .pending_for(&node, proof == Proof::Valid)
                    .map(|sealed| json!(Envelope { sealed }))
                    .ok_or(()),
            },
            None => Err(()),
        },
        (Method::Get, "/v1/salon") => match (param(query, "noeud"), param(query, "salon")) {
            (Some(node), Some(room)) if is_hex_key(&node) && is_room(&room) => {
                let recent = m
                    .rooms
                    .lock()
                    .map(|r| r.backlog(&room, now()))
                    .unwrap_or_default();
                m.seal_for(&node, &recent)
                    .map(|sealed| json!(Envelope { sealed }))
                    .ok_or(())
            }
            _ => Err(()),
        },
        (Method::Get, "/v1/salon-fiche") => match (param(query, "noeud"), param(query, "salon")) {
            (Some(node), Some(room)) if is_hex_key(&node) && is_listing_room(&room) => m
                .seal_for(&node, &m.listing_backlog(&room))
                .map(|sealed| json!(Envelope { sealed }))
                .ok_or(()),
            _ => Err(()),
        },
        _ => return None,
    };
    let json = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    Some(match reply {
        Ok(value) => Response::from_string(value.to_string()).with_header(json),
        Err(()) => Response::from_string("{}")
            .with_status_code(400)
            .with_header(json),
    })
}

fn announce(m: &Messaging, request: &mut Request) -> Result<serde_json::Value, ()> {
    // Venue par Iroh : on lui répondra par l'alias de son pair, qui passe
    // même derrière un CGNAT.
    if let Some(alias) = crate::quic::route_of(request.remote_addr()) {
        let p: Presences = body(request)?;
        m.merge(alias, p);
        return Ok(json!({}));
    }
    let from = match crate::quic::front::origin(request.remote_addr()) {
        Some(crate::quic::front::Origin::Direct(from)) => Some(from),
        // Tests : appel direct du serveur, sans porte d'entrée.
        None if m.allow_local => request.remote_addr().copied(),
        _ => None,
    };
    let ip = match from {
        Some(SocketAddr::V4(a)) if m.may_call(a) => *a.ip(),
        _ => return Err(()),
    };
    let p: Presences = body(request)?;
    if p.port == 0 {
        return Err(());
    }
    m.merge(SocketAddrV4::new(ip, p.port), p);
    Ok(json!({}))
}

/// Écart toléré entre l'heure d'une preuve de relève et la nôtre.
const PROOF_WINDOW: u64 = 10 * 60;

#[derive(Debug, PartialEq, Eq)]
enum Proof {
    /// Ancienne version, qui ne prouve rien : on lui donne son courrier
    /// sans l'écourter (il reste jusqu'à son expiration, et le destinataire
    /// ignore les doublons).
    Missing,
    Valid,
    Invalid,
}

/// Le service qui relève le courrier de `node` prouve qu'il en détient la
/// clé privée (voir `BoxKey::proof_for`) : sinon n'importe qui pourrait
/// faire expirer en une heure le courrier qui attend un autre service.
fn pickup_proof(m: &Messaging, node: &str, query: &str) -> Proof {
    let (Some(at), Some(given)) = (param(query, "t"), param(query, "preuve")) else {
        return Proof::Missing;
    };
    let fresh = at
        .parse::<u64>()
        .is_ok_and(|at| at.abs_diff(now()) <= PROOF_WINDOW);
    let expected = fresh
        .then(|| veldra_core::seal::decode_public(node))
        .flatten()
        .and_then(|key| m.node.proof_for(&key, &pickup_context(node, &at)))
        .map(hex::encode);
    match expected {
        Some(expected) if veldra_core::local_api::constant_time_eq(&expected, &given) => {
            Proof::Valid
        }
        _ => Proof::Invalid,
    }
}

pub(super) fn pickup_context(node: &str, at: &str) -> String {
    format!("attente:{node}:{at}")
}

fn body<T: serde::de::DeserializeOwned>(request: &mut Request) -> Result<T, ()> {
    let mut raw = Vec::new();
    request
        .as_reader()
        .take(MAX_BODY)
        .read_to_end(&mut raw)
        .map_err(|_| ())?;
    serde_json::from_slice(&raw).map_err(|_| ())
}

fn param(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|kv| kv.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| v.to_owned())
}

impl Messaging {
    /// Présences des utilisateurs de ce PC.
    pub(super) fn presences(&self, port: u16) -> Presences {
        let users = self
            .directory
            .lock()
            .map(|d| d.local())
            .unwrap_or_default()
            .into_iter()
            .map(|(presence, online)| Announced { presence, online })
            .collect();
        Presences {
            node: self.node_hex.clone(),
            port,
            users,
            listings: true,
        }
    }

    /// Range les présences données par un autre service, après vérification.
    pub(super) fn merge(&self, route: SocketAddrV4, p: Presences) {
        if p.node == self.node_hex || !is_hex_key(&p.node) {
            return;
        }
        let now = now();
        if p.listings {
            self.listing_node_seen(&p.node, now);
        }
        let valid = p
            .users
            .into_iter()
            .take(MAX_USERS)
            .filter(|a| a.presence.node == p.node && a.presence.is_valid(now))
            .map(|a| (a.presence, a.online));
        if let Ok(mut d) = self.directory.lock() {
            d.merge_remote(route, valid, now);
        }
    }

    /// Courrier en attente pour un service, scellé pour lui.
    /// `confirmed` : le service a prouvé qui il est, la relève peut écourter
    /// le courrier.
    fn pending_for(&self, node: &str, confirmed: bool) -> Option<String> {
        let now = now();
        let pending = self.store.lock().ok()?.all_pending(now).ok()?;
        // Une réponse reste sous 6 Mo (scellée puis en hexadécimal, 12 Mo) :
        // le reste partira à la relève suivante.
        let mut budget: usize = 6 * 1024 * 1024;
        // Un message privé part avec sa preuve de travail, faite en
        // arrière-plan juste après son écriture.
        let mine: Vec<_> = pending
            .into_iter()
            .filter(|p| serde_json::from_str::<Letter>(&p.letter).is_ok_and(|l| !l.needs_work()))
            .filter(|p| self.node_for(p).is_some_and(|n| n == node))
            .take_while(|p| match budget.checked_sub(p.letter.len()) {
                Some(rest) => {
                    budget = rest;
                    true
                }
                None => false,
            })
            .collect();
        let letters: Vec<Letter> = mine
            .iter()
            .filter_map(|p| serde_json::from_str(&p.letter).ok())
            .collect();
        let sealed = self.seal_for(node, &letters)?;
        if !confirmed {
            return Some(sealed);
        }
        if let Ok(store) = self.store.lock() {
            for p in &mine {
                let _ = store.picked_up(p.id, now);
            }
        }
        Some(sealed)
    }
}
