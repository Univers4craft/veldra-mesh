//! Iroh peer directory, shared from peer to peer.
//!
//! Each Veldra gives its "card" (Iroh identifier, home relay,
//! direct addresses), the list of peers it joined recently and the
//! relays it knows (public route `GET /v1/iroh`). Thus a PC behind
//! a CGNAT, absent from the DHT rendezvous (nobody can call it), is
//! known to others as soon as it has joined a single Veldra.
//!
//! A received card is only a lead: it is passed on to others
//! only after a successful connection, whose QUIC handshake proves
//! the identifier. Nothing is written to disk.

use std::collections::HashMap;
use std::net::{SocketAddr, SocketAddrV4};

use iroh::{EndpointAddr, EndpointId, RelayUrl, TransportAddr};
use serde::{Deserialize, Serialize};

/// A peer joined within this delay is passed on to others.
pub const FRESH: u64 = 30 * 60;
/// A lead never joined is forgotten after this delay.
const FORGET: u64 = 2 * 60 * 60;
const MAX_ENTRIES: usize = 2000;
pub const MAX_LISTED: usize = 200;
pub const MAX_RELAYS: usize = 32;
pub const MAX_ADDRS: usize = 8;
/// First delay before retrying an unreachable peer (doubled on each failure).
const RETRY: u64 = 30;
const MAX_RETRY: u64 = 30 * 60;
/// Cap for a peer we have just heard from (its card is still circulating):
/// it is probably alive, just starting up or rejoining
/// its relay.
const MAX_RETRY_HEARD: u64 = 2 * 60;
/// A card received less than this delay ago counts as "heard" (an
/// HTTP peer that speaks Iroh passes on its card every quarter of an hour).
const HEARD: u64 = 20 * 60;

/// How to reach an Iroh peer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// Iroh identifier (Ed25519 public key), in hexadecimal.
    pub id: String,
    /// Relay where it is registered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// Direct UDP addresses.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<SocketAddr>,
}

/// What `GET /v1/iroh` returns.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectoryPage {
    #[serde(rename = "moi")]
    pub me: Card,
    #[serde(default)]
    #[serde(rename = "pairs")]
    pub peers: Vec<Card>,
    #[serde(default)]
    #[serde(rename = "relais")]
    pub relays: Vec<String>,
}

impl Card {
    pub fn from_addr(addr: &EndpointAddr) -> Self {
        Self {
            id: hex::encode(addr.id.as_bytes()),
            relay: addr.relay_urls().next().map(|u| u.to_string()),
            addrs: addr.ip_addrs().copied().take(MAX_ADDRS).collect(),
        }
    }

    pub fn endpoint_id(&self) -> Option<EndpointId> {
        let raw: [u8; 32] = hex::decode(&self.id).ok()?.try_into().ok()?;
        EndpointId::from_bytes(&raw).ok()
    }

    pub fn to_addr(&self) -> Option<EndpointAddr> {
        let id = self.endpoint_id()?;
        let mut addrs: Vec<TransportAddr> =
            self.addrs.iter().map(|a| TransportAddr::Ip(*a)).collect();
        if let Some(url) = self
            .relay
            .as_deref()
            .and_then(|r| r.parse::<RelayUrl>().ok())
        {
            addrs.push(TransportAddr::Relay(url));
        }
        Some(EndpointAddr::from_parts(id, addrs))
    }

    /// Keeps what is safe to try. Private addresses are only allowed
    /// on the card a peer gives of itself (same local network).
    pub fn sanitized(mut self, own_card: bool, allow_local: bool) -> Option<Self> {
        self.endpoint_id()?;
        self.id = self.id.to_ascii_lowercase();
        self.relay = self
            .relay
            .as_deref()
            .and_then(|r| super::relay::parse_url(r, allow_local))
            .map(|u| u.to_string());
        self.addrs.retain(|a| match a {
            SocketAddr::V4(v4) => {
                v4.port() != 0
                    && (allow_local
                        || veldra_core::network::is_public_ipv4(*v4.ip())
                        || (own_card && v4.ip().is_private()))
            }
            SocketAddr::V6(v6) => {
                v6.port() != 0
                    && (allow_local || veldra_core::network::is_public_ip((*v6.ip()).into()))
            }
        });
        self.addrs.truncate(MAX_ADDRS);
        (self.relay.is_some() || !self.addrs.is_empty()).then_some(self)
    }
}

struct Entry {
    card: Card,
    /// Last successful connection (0: never).
    verified: u64,
    learned: u64,
    next_try: u64,
    fails: u32,
}

/// First retry of an HTTP peer that has not given its Iroh card.
const ASK_RETRY: u64 = 60;

#[derive(Default)]
pub struct Directory {
    entries: HashMap<String, Entry>,
    /// Known relays (address → last time seen).
    relays: HashMap<String, u64>,
    /// HTTP peers (old route) already queried: address → (date, consecutive
    /// failures).
    asked: HashMap<SocketAddrV4, (u64, u32)>,
    /// HTTP address of a peer → its Iroh identifier.
    direct: HashMap<SocketAddrV4, String>,
}

impl Directory {
    /// Remembers a lead (without overwriting an already verified, richer card).
    pub fn learn(&mut self, card: Card, now: u64) {
        if self.entries.len() >= MAX_ENTRIES && !self.entries.contains_key(&card.id) {
            return;
        }
        match self.entries.get_mut(&card.id) {
            Some(e) => {
                if e.verified == 0 || card.relay.is_some() {
                    e.card = card;
                }
                e.learned = now;
            }
            None => {
                self.entries.insert(
                    card.id.clone(),
                    Entry {
                        card,
                        verified: 0,
                        learned: now,
                        next_try: 0,
                        fails: 0,
                    },
                );
            }
        }
    }

    /// Successful connection with this peer (fresh card if we have it).
    pub fn verified(&mut self, id: &str, card: Option<Card>, now: u64) {
        let entry = self.entries.entry(id.to_owned()).or_insert_with(|| Entry {
            card: Card {
                id: id.to_owned(),
                relay: None,
                addrs: Vec::new(),
            },
            verified: 0,
            learned: now,
            next_try: 0,
            fails: 0,
        });
        if let Some(card) = card {
            entry.card = card;
        }
        entry.verified = now;
        entry.fails = 0;
        entry.next_try = 0;
    }

    /// Connection failure: we will retry later, and later and later.
    pub fn failed(&mut self, id: &str, now: u64) {
        if let Some(e) = self.entries.get_mut(id) {
            e.fails = e.fails.saturating_add(1);
            let heard = now.saturating_sub(e.learned.max(e.verified)) < HEARD;
            let cap = if heard { MAX_RETRY_HEARD } else { MAX_RETRY };
            let wait = RETRY.saturating_mul(1 << (e.fails - 1).min(6)).min(cap);
            e.next_try = now + wait;
        }
    }

    /// Leads to try now (excluding `skip`).
    pub fn due(&self, now: u64, skip: &dyn Fn(&str) -> bool, limit: usize) -> Vec<Card> {
        let mut list: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| e.next_try <= now && !skip(&e.card.id))
            .collect();
        // Peers already joined first, then the most recent leads.
        list.sort_by_key(|e| (std::cmp::Reverse(e.verified), std::cmp::Reverse(e.learned)));
        list.into_iter()
            .take(limit)
            .map(|e| e.card.clone())
            .collect()
    }

    pub fn card(&self, id: &str) -> Option<Card> {
        self.entries.get(id).map(|e| e.card.clone())
    }

    pub fn is_fresh(&self, id: &str, now: u64) -> bool {
        self.entries
            .get(id)
            .is_some_and(|e| e.verified > 0 && now.saturating_sub(e.verified) < FRESH)
    }

    /// What we give to others: its card, the recently joined peers and
    /// the known relays.
    pub fn listing(&self, me: Card, now: u64) -> DirectoryPage {
        let mut peers: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| {
                e.verified > 0 && now.saturating_sub(e.verified) < FRESH && e.card.id != me.id
            })
            .collect();
        peers.sort_by_key(|e| std::cmp::Reverse(e.verified));
        DirectoryPage {
            me: me,
            peers: peers
                .into_iter()
                .take(MAX_LISTED)
                .map(|e| e.card.clone())
                .filter(|c| c.relay.is_some() || !c.addrs.is_empty())
                .collect(),
            relays: self.relays(now),
        }
    }

    pub fn add_relay(&mut self, url: &str, now: u64) {
        if self.relays.len() < MAX_RELAYS * 4 || self.relays.contains_key(url) {
            self.relays.insert(url.to_owned(), now);
        }
    }

    /// Relays seen less than an hour ago, most recent first.
    pub fn relays(&self, now: u64) -> Vec<String> {
        let mut list: Vec<(&String, &u64)> = self
            .relays
            .iter()
            .filter(|(_, at)| now.saturating_sub(**at) < 60 * 60)
            .collect();
        list.sort_by_key(|(url, at)| (std::cmp::Reverse(**at), (*url).clone()));
        list.into_iter()
            .take(MAX_RELAYS)
            .map(|(u, _)| u.clone())
            .collect()
    }

    /// True if this HTTP peer must be (re)queried: every `every` s if
    /// it answered, much sooner if it did not answer (not up to date yet,
    /// restarting, overloaded): 60 s, then every 2 min. A
    /// query costs one small HTTP request.
    pub fn should_ask(&self, peer: SocketAddrV4, now: u64, every: u64) -> bool {
        self.asked.get(&peer).is_none_or(|(at, misses)| {
            let wait = match misses {
                0 => every,
                1 => ASK_RETRY.min(every),
                _ => (2 * ASK_RETRY).min(every),
            };
            now.saturating_sub(*at) >= wait
        })
    }

    pub fn asked(&mut self, peer: SocketAddrV4, id: Option<&str>, now: u64) {
        let misses = match id {
            Some(_) => 0,
            None => self
                .asked
                .get(&peer)
                .map_or(0, |(_, m)| *m)
                .saturating_add(1),
        };
        self.asked.insert(peer, (now, misses));
        match id {
            Some(id) => {
                self.direct.insert(peer, id.to_owned());
            }
            None => {
                self.direct.remove(&peer);
            }
        }
    }

    /// Known HTTP addresses of this Iroh peer.
    pub fn direct_of(&self, id: &str) -> Vec<SocketAddrV4> {
        self.direct
            .iter()
            .filter(|(_, i)| *i == id)
            .map(|(a, _)| *a)
            .collect()
    }

    /// Forgets old leads.
    pub fn prune(&mut self, now: u64) {
        self.entries.retain(|_, e| {
            let last = e.verified.max(e.learned);
            now.saturating_sub(last) < FORGET
        });
        self.relays
            .retain(|_, at| now.saturating_sub(*at) < 6 * 60 * 60);
        self.asked
            .retain(|_, (at, _)| now.saturating_sub(*at) < FORGET);
        let asked = &self.asked;
        self.direct.retain(|a, _| asked.contains_key(a));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silent_http_peer_is_requeried_quickly() {
        let mut d = Directory::default();
        let p: SocketAddrV4 = "8.8.8.8:47812".parse().unwrap();
        let every = 15 * 60;
        assert!(d.should_ask(p, 0, every));
        d.asked(p, None, 0);
        assert!(!d.should_ask(p, 59, every));
        assert!(d.should_ask(p, 60, every));
        d.asked(p, None, 60);
        assert!(!d.should_ask(p, 60 + 119, every));
        assert!(d.should_ask(p, 60 + 120, every));
        for i in 0..20 {
            d.asked(p, None, 1000 + i);
        }
        // Never more than 2 min of waiting as long as it does not answer.
        assert!(d.should_ask(p, 1019 + 120, every));
        d.asked(p, Some("abc"), 5000);
        assert!(!d.should_ask(p, 5000 + every - 1, every));
        assert!(d.should_ask(p, 5000 + every, every));
    }

    fn card(n: u8, relay: Option<&str>) -> Card {
        let id = iroh::SecretKey::from_bytes(&[n; 32]).public();
        Card {
            id: hex::encode(id.as_bytes()),
            relay: relay.map(str::to_owned),
            addrs: Vec::new(),
        }
    }

    #[test]
    fn map_is_only_given_back_once_verified() {
        let mut d = Directory::default();
        let me = card(1, Some("http://8.8.8.8:47812/"));
        let other = card(2, Some("http://8.8.4.4:47812/"));
        d.learn(other.clone(), 100);
        assert!(d.listing(me.clone(), 100).peers.is_empty());
        d.verified(&other.id, None, 110);
        assert_eq!(d.listing(me.clone(), 120).peers, vec![other.clone()]);
        // Too old: no longer passed on.
        assert!(d.listing(me, 110 + FRESH).peers.is_empty());
    }

    #[test]
    fn failures_space_out_attempts() {
        let mut d = Directory::default();
        let other = card(3, Some("http://8.8.4.4:47812/"));
        d.learn(other.clone(), 0);
        let none = |_: &str| false;
        assert_eq!(d.due(0, &none, 10).len(), 1);
        d.failed(&other.id, 0);
        assert!(d.due(10, &none, 10).is_empty());
        assert_eq!(d.due(30, &none, 10).len(), 1);
        // Card heard recently: never more than 2 min between two tries.
        for _ in 0..10 {
            d.failed(&other.id, 100);
        }
        assert!(d.due(219, &none, 10).is_empty());
        assert_eq!(d.due(220, &none, 10).len(), 1);
        // No news for a long time: we space out up to 30 min.
        d.failed(&other.id, 5_000);
        assert!(d.due(5_000 + 29 * 60, &none, 10).is_empty());
        assert_eq!(d.due(5_000 + 30 * 60, &none, 10).len(), 1);
    }

    #[test]
    fn cleaned_maps() {
        let mut c = card(4, Some("http://192.168.1.5:47812/"));
        c.addrs = vec![
            "192.168.1.5:47812".parse().unwrap(),
            "8.8.8.8:5000".parse().unwrap(),
        ];
        // Relayed by another: neither private relay nor address.
        let relayed = c.clone().sanitized(false, false).unwrap();
        assert_eq!(relayed.relay, None);
        assert_eq!(
            relayed.addrs,
            vec!["8.8.8.8:5000".parse::<SocketAddr>().unwrap()]
        );
        // Given by the peer itself: the local network address passes.
        assert_eq!(c.clone().sanitized(true, false).unwrap().addrs.len(), 2);
        // Invalid identifier: refused.
        c.id = "zz".into();
        assert!(c.sanitized(true, false).is_none());
    }

    #[test]
    fn map_to_iroh_address() {
        let c = card(5, Some("http://8.8.8.8:47812/"));
        let addr = c.to_addr().unwrap();
        assert_eq!(
            Card::from_addr(&addr).relay.as_deref(),
            Some("http://8.8.8.8:47812/")
        );
    }
}
