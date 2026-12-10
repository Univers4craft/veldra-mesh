//! Messaging routes of the public server (the listings one, port 47812).
//!
//! Everything that goes out is sealed for the requesting service, except
//! presence, which is public by nature (nickname, room and public keys,
//! signed by each user).

use std::io::Read;
use std::net::{SocketAddr, SocketAddrV4};

use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::{Header, Method, Request, Response};
use veldra_core::messaging::{is_hex_key, is_listing_room, is_room, Presence};

use super::{now, Letter, Messaging};

/// A letter may carry an attachment (500 KB at most, encoded twice).
const MAX_BODY: u64 = 4 * 1024 * 1024;
/// No more users announced by a single service.
pub const MAX_USERS: usize = 32;

#[derive(Serialize, Deserialize)]
pub struct Announced {
    pub presence: Presence,
    pub online: bool,
}

/// Presence of a service: what it gives, and what it sends to the
/// others (with its port, to be reached even if it is not at the rendezvous).
#[derive(Serialize, Deserialize)]
pub struct Presences {
    pub node: String,
    #[serde(default)]
    pub port: u16,
    pub users: Vec<Announced>,
    /// This service knows listing rooms (older versions do not
    /// send it: they do not receive these messages).
    #[serde(default)]
    #[serde(rename = "fiches")]
    pub listings: bool,
}

#[derive(Serialize, Deserialize)]
pub struct Envelope {
    pub sealed: String,
}

type Reply = Response<std::io::Cursor<Vec<u8>>>;

/// Answers a messaging route; `None` if the route is not one.
pub fn handle(m: &Messaging, request: &mut Request) -> Option<Reply> {
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((url.as_str(), ""));
    let method = request.method().clone();
    let reply = match (method, path) {
        (Method::Get, "/v1/presence") => Ok(json!(m.presences(0))),
        (Method::Post, "/v1/presence") => announce(m, request),
        // Disk sleep: nothing is written during rest. Unacknowledged
        // mail stays with the sender, who retries later.
        (Method::Post, "/v1/courrier") if crate::disk_sleep::resting() => Err(()),
        (Method::Post, "/v1/courrier") => {
            let from = crate::quic::provenance(request.remote_addr());
            body::<Envelope>(request)
                .and_then(|e| m.open_from::<Letter>(&e.sealed).ok_or(()))
                .and_then(|letter| {
                    // A refused private message (without valid proof of work,
                    // quota, recipient who is not here) is not
                    // acknowledged: the sender keeps it and retries, instead
                    // of believing it delivered and erasing it. A message already
                    // kept here is acknowledged, otherwise it would be resent in a loop.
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
    let json = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    Some(match reply {
        Ok(value) => Response::from_string(value.to_string()).with_header(json),
        Err(()) => Response::from_string("{}")
            .with_status_code(400)
            .with_header(json),
    })
}

fn announce(m: &Messaging, request: &mut Request) -> Result<serde_json::Value, ()> {
    // Came through Iroh: we will answer through its peer's alias, which works
    // even behind a CGNAT.
    if let Some(alias) = crate::quic::route_of(request.remote_addr()) {
        let p: Presences = body(request)?;
        m.merge(alias, p);
        return Ok(json!({}));
    }
    let from = match crate::quic::front::origin(request.remote_addr()) {
        Some(crate::quic::front::Origin::Direct(from)) => Some(from),
        // Tests: direct call of the server, without a front door.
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

/// Tolerated gap between the time of a survey proof and ours.
const PROOF_WINDOW: u64 = 10 * 60;

#[derive(Debug, PartialEq, Eq)]
enum Proof {
    /// Old version, which proves nothing: we give it its mail
    /// without shortening it (it stays until it expires, and the recipient
    /// ignores duplicates).
    Missing,
    Valid,
    Invalid,
}

/// The service surveying the mail of `node` proves it holds its
/// private key (see `BoxKey::proof_for`): otherwise anyone could
/// make the mail waiting for another service expire within an hour.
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
    /// Presence of this PC's users.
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

    /// Stores the presence given by another service, after verification.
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

    /// Pending mail for a service, sealed for it.
    /// `confirmed`: the service proved who it is, the survey may shorten
    /// the mail.
    fn pending_for(&self, node: &str, confirmed: bool) -> Option<String> {
        let now = now();
        let pending = self.store.lock().ok()?.all_pending(now).ok()?;
        // A response stays under 6 MB (sealed then in hexadecimal, 12 MB):
        // the rest will go at the next survey.
        let mut budget: usize = 6 * 1024 * 1024;
        // A private message goes with its proof of work, done in the
        // background right after it is written.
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
