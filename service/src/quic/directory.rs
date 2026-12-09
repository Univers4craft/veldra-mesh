//! Annuaire des pairs Iroh, partagé de proche en proche.
//!
//! Chaque Veldra donne sa « carte » (identifiant Iroh, relais d'attache,
//! adresses directes), la liste des pairs qu'il a joints récemment et les
//! relais qu'il connaît (route publique `GET /v1/iroh`). Ainsi un PC derrière
//! un CGNAT, absent du rendez-vous DHT (personne ne peut l'appeler), est
//! connu des autres dès qu'il a joint un seul Veldra.
//!
//! Une carte reçue n'est qu'une piste : elle n'est redonnée aux autres
//! qu'après une connexion réussie, dont la poignée de main QUIC prouve
//! l'identifiant. Rien n'est écrit sur le disque.

use std::collections::HashMap;
use std::net::{SocketAddr, SocketAddrV4};

use iroh::{EndpointAddr, EndpointId, RelayUrl, TransportAddr};
use serde::{Deserialize, Serialize};

/// Un pair joint depuis ce délai est redonné aux autres.
pub const FRESH: u64 = 30 * 60;
/// Une piste jamais jointe est oubliée après ce délai.
const FORGET: u64 = 2 * 60 * 60;
const MAX_ENTRIES: usize = 2000;
pub const MAX_LISTED: usize = 200;
pub const MAX_RELAYS: usize = 32;
pub const MAX_ADDRS: usize = 8;
/// Premier délai avant de réessayer un pair injoignable (doublé à chaque échec).
const RETRY: u64 = 30;
const MAX_RETRY: u64 = 30 * 60;
/// Plafond pour un pair qu'on vient d'entendre (sa carte circule encore) :
/// il est sans doute vivant, juste en train de démarrer ou de rejoindre
/// son relais.
const MAX_RETRY_HEARD: u64 = 2 * 60;
/// Une carte reçue depuis moins de ce délai compte comme « entendue » (un
/// pair HTTP qui parle Iroh redonne sa carte tous les quarts d'heure).
const HEARD: u64 = 20 * 60;

/// Comment joindre un pair Iroh.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    /// Identifiant Iroh (clé publique Ed25519), en hexadécimal.
    pub id: String,
    /// Relais où il est inscrit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relay: Option<String>,
    /// Adresses UDP directes.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub addrs: Vec<SocketAddr>,
}

/// Ce que donne `GET /v1/iroh`.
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

    /// Garde ce qui est sûr à essayer. Les adresses privées ne sont admises
    /// que sur la carte qu'un pair donne de lui-même (même réseau local).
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
    /// Dernière connexion réussie (0 : jamais).
    verified: u64,
    learned: u64,
    next_try: u64,
    fails: u32,
}

/// Premier nouvel essai d'un pair HTTP qui n'a pas donné sa carte Iroh.
const ASK_RETRY: u64 = 60;

#[derive(Default)]
pub struct Directory {
    entries: HashMap<String, Entry>,
    /// Relais connus (adresse → dernière fois vus).
    relays: HashMap<String, u64>,
    /// Pairs HTTP (ancienne voie) déjà interrogés : adresse → (date, échecs
    /// de suite).
    asked: HashMap<SocketAddrV4, (u64, u32)>,
    /// Adresse HTTP d'un pair → son identifiant Iroh.
    direct: HashMap<SocketAddrV4, String>,
}

impl Directory {
    /// Retient une piste (sans écraser une carte déjà vérifiée plus riche).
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

    /// Connexion réussie avec ce pair (carte fraîche si on l'a).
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

    /// Échec de connexion : on réessaiera plus tard, de plus en plus tard.
    pub fn failed(&mut self, id: &str, now: u64) {
        if let Some(e) = self.entries.get_mut(id) {
            e.fails = e.fails.saturating_add(1);
            let heard = now.saturating_sub(e.learned.max(e.verified)) < HEARD;
            let cap = if heard { MAX_RETRY_HEARD } else { MAX_RETRY };
            let wait = RETRY.saturating_mul(1 << (e.fails - 1).min(6)).min(cap);
            e.next_try = now + wait;
        }
    }

    /// Pistes à tenter maintenant (hors `skip`).
    pub fn due(&self, now: u64, skip: &dyn Fn(&str) -> bool, limit: usize) -> Vec<Card> {
        let mut list: Vec<&Entry> = self
            .entries
            .values()
            .filter(|e| e.next_try <= now && !skip(&e.card.id))
            .collect();
        // Les pairs déjà joints d'abord, puis les pistes les plus récentes.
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

    /// Ce qu'on donne aux autres : sa carte, les pairs joints récemment et
    /// les relais connus.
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

    /// Relais vus depuis moins d'une heure, les plus récents d'abord.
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

    /// Vrai si ce pair HTTP doit être (re)interrogé : tous les `every` s'il
    /// a répondu, bien plus tôt s'il n'a pas répondu (pas encore à jour,
    /// en train de redémarrer, saturé) : 60 s, puis toutes les 2 min. Une
    /// demande coûte une petite requête HTTP.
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

    /// Adresses HTTP connues de ce pair Iroh.
    pub fn direct_of(&self, id: &str) -> Vec<SocketAddrV4> {
        self.direct
            .iter()
            .filter(|(_, i)| *i == id)
            .map(|(a, _)| *a)
            .collect()
    }

    /// Oublie les vieilles pistes.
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
        // Jamais plus de 2 min d'attente tant qu'il ne répond pas.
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
        // Trop vieux : plus redonné.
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
        // Carte entendue récemment : jamais plus de 2 min entre deux essais.
        for _ in 0..10 {
            d.failed(&other.id, 100);
        }
        assert!(d.due(219, &none, 10).is_empty());
        assert_eq!(d.due(220, &none, 10).len(), 1);
        // Plus de nouvelles depuis longtemps : on espace jusqu'à 30 min.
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
        // Relayée par un autre : ni relais ni adresse privés.
        let relayed = c.clone().sanitized(false, false).unwrap();
        assert_eq!(relayed.relay, None);
        assert_eq!(
            relayed.addrs,
            vec!["8.8.8.8:5000".parse::<SocketAddr>().unwrap()]
        );
        // Donnée par le pair lui-même : l'adresse du réseau local passe.
        assert_eq!(c.clone().sanitized(true, false).unwrap().addrs.len(), 2);
        // Identifiant invalide : refusée.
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
