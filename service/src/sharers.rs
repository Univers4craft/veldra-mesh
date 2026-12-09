//! Entraide entre Veldra : quand un téléchargement ne trouve personne
//! depuis un moment, on demande aux Veldra connectés (Maillage, Iroh ou
//! voie HTTP) s'ils partagent ce torrent en ce moment. Ceux qui disent oui
//! sont branchés comme pairs sur le téléchargement, sans attendre le DHT.
//!
//! La réponse est automatique. Pour la vie privée et contre l'abus :
//! - on ne répond que pour l'empreinte demandée, par oui ou par non, et
//!   seulement si le torrent tourne vraiment ici (jamais de liste) ;
//! - un torrent privé, en pause ou encore vide n'est jamais annoncé ;
//! - chaque demandeur a un quota par heure (identifiant Iroh ou bloc /24),
//!   et tout le serveur un quota global ;
//! - on ne dit rien que le BitTorrent ne dise déjà : l'adresse de ce PC
//!   est déjà vue par tout pair du torrent ;
//! - le partageur se connecte aussi au demandeur (utile s'il est derrière
//!   une box fermée), mais seulement à l'adresse d'où vient vraiment la
//!   demande, jamais à une adresse fournie, et pas plus d'une fois par
//!   10 minutes et par torrent ;
//! - côté demandeur : au plus un torrent par minute, 15 minutes entre deux
//!   demandes pour le même, à 50 Veldra au plus.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr, SocketAddrV4};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Request, Response};
use veldra_core::settings::Settings;

use crate::peers::PeerList;
use crate::torrent::Engine;

/// Attente sans aucun pair avant de demander aux Veldra connectés.
const ASK_AFTER: u64 = 2 * 60;
/// Délai entre deux demandes pour le même torrent.
const ASK_EVERY: u64 = 15 * 60;
/// Un tour par minute, un torrent par tour.
const ROUND: Duration = Duration::from_secs(60);
const MAX_PEERS: usize = 50;
const PARALLEL: usize = 8;
const ANSWER_TIMEOUT: Duration = Duration::from_secs(8);
/// Demandes reçues par heure : par demandeur, et en tout.
const QUOTA_PER_ASKER: u32 = 60;
const QUOTA_TOTAL: u32 = 1_200;
const HOUR: u64 = 3_600;
/// Connexion du partageur vers un même demandeur, pour un même torrent.
const DIAL_EVERY: u64 = 10 * 60;

fn now() -> u64 {
    crate::import::text::now()
}

/// Où en est la demande pour un téléchargement (affiché dans l'encadré
/// « Veuillez patienter »).
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct State {
    /// Veldra connectés interrogés au dernier tour.
    #[serde(rename = "demandes")]
    pub requests: u32,
    /// Ceux qui partagent ce torrent en ce moment.
    #[serde(rename = "partageurs")]
    pub sharers: u32,
    /// Heure de la dernière demande (secondes).
    pub le: u64,
}

fn states() -> &'static Mutex<HashMap<String, State>> {
    static E: OnceLock<Mutex<HashMap<String, State>>> = OnceLock::new();
    E.get_or_init(Mutex::default)
}

/// Dernière demande faite pour ce torrent, s'il y en a eu une.
pub fn state(hash: &str) -> Option<State> {
    states().lock().ok()?.get(hash).copied()
}

static ENGINE: OnceLock<Engine> = OnceLock::new();

pub fn start(
    rt: &tokio::runtime::Handle,
    engine: Engine,
    settings: Arc<RwLock<Settings>>,
    peers: PeerList,
) {
    let _ = ENGINE.set(engine.clone());
    rt.spawn(run(engine, settings, peers));
}

fn enabled(settings: &RwLock<Settings>) -> bool {
    settings.read().map(|s| s.sources.peers).unwrap_or(false)
}

/// Réponse d'un Veldra qui partage le torrent demandé.
#[derive(Serialize, Deserialize)]
struct Yes {
    /// Port des torrents du partageur.
    port: u16,
}

/// Choix des demandes à faire : chaque torrent attend `ASK_AFTER` sans
/// personne, puis est redemandé toutes les `ASK_EVERY` au plus ; le plus
/// anciennement demandé passe d'abord.
#[derive(Default)]
struct Planning {
    since: HashMap<String, u64>,
    asked: HashMap<String, u64>,
}

impl Planning {
    fn next(&mut self, waiting: &[String], now: u64) -> Option<String> {
        self.since.retain(|h, _| waiting.contains(h));
        self.asked.retain(|h, _| waiting.contains(h));
        for h in waiting {
            self.since.entry(h.clone()).or_insert(now);
        }
        let due = waiting
            .iter()
            .filter(|h| now.saturating_sub(self.since[*h]) >= ASK_AFTER)
            .filter(|h| {
                self.asked
                    .get(*h)
                    .is_none_or(|at| now.saturating_sub(*at) >= ASK_EVERY)
            })
            .min_by_key(|h| self.asked.get(*h).copied().unwrap_or(0))?
            .clone();
        self.asked.insert(due.clone(), now);
        Some(due)
    }
}

async fn run(engine: Engine, settings: Arc<RwLock<Settings>>, peers: PeerList) {
    let Ok(client) = crate::safe_http::peer_client(ANSWER_TIMEOUT, ANSWER_TIMEOUT) else {
        return;
    };
    let mut planning = Planning::default();
    loop {
        tokio::time::sleep(ROUND).await;
        let e = engine.clone();
        let waiting = tokio::task::spawn_blocking(move || e.waiting())
            .await
            .unwrap_or_default();
        if let Ok(mut map) = states().lock() {
            map.retain(|h, _| waiting.contains(h));
        }
        if !enabled(&settings) {
            continue;
        }
        let Some(hash) = planning.next(&waiting, now()) else {
            continue;
        };
        let list: Vec<SocketAddrV4> = crate::peers::usable(&peers)
            .into_iter()
            .take(MAX_PEERS)
            .collect();
        if list.is_empty() {
            continue;
        }
        let found = ask_all(&client, &hash, &list, engine.torrent_port()).await;
        if !found.is_empty() {
            engine.add_peers(&hash, &found);
        }
        if let Ok(mut map) = states().lock() {
            map.insert(
                hash,
                State {
                    requests: list.len() as u32,
                    sharers: found.len() as u32,
                    le: now(),
                },
            );
        }
    }
}

/// Demande à chaque Veldra s'il partage ce torrent ; rend les adresses
/// BitTorrent de ceux qui disent oui.
async fn ask_all(
    client: &reqwest::Client,
    hash: &str,
    peers: &[SocketAddrV4],
    my_port: Option<u16>,
) -> Vec<SocketAddr> {
    let limit = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
    let mut tasks = tokio::task::JoinSet::new();
    for &peer in peers {
        let Some(ip) = crate::quic::ip_of_peer(peer).filter(|ip| dialable(*ip)) else {
            continue;
        };
        let url = match my_port {
            Some(p) => format!("http://{peer}/v1/partage?hash={hash}&port={p}"),
            None => format!("http://{peer}/v1/partage?hash={hash}"),
        };
        let (client, limit) = (client.clone(), limit.clone());
        tasks.spawn(async move {
            let _permit = limit.acquire().await.ok()?;
            let resp = client.get(&url).send().await.ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let raw = resp.bytes().await.ok()?;
            if raw.len() > 1024 {
                return None;
            }
            let oui: Yes = serde_json::from_slice(&raw).ok()?;
            (oui.port != 0).then(|| SocketAddr::new(ip, oui.port))
        });
    }
    let mut found = Vec::new();
    while let Some(r) = tasks.join_next().await {
        if let Ok(Some(addr)) = r {
            if !found.contains(&addr) {
                found.push(addr);
            }
        }
    }
    found
}

/// Adresse à laquelle un moteur torrent peut se connecter.
fn dialable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !(v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_multicast()
                || v4.is_broadcast()
                || v4.is_link_local())
        }
        IpAddr::V6(v6) => {
            let link_local = (v6.segments()[0] & 0xffc0) == 0xfe80;
            !(v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() || link_local)
        }
    }
}

/// Quotas des demandes reçues, par fenêtre d'une heure.
#[derive(Default)]
struct Quotas {
    window: u64,
    total: u32,
    per_asker: HashMap<String, u32>,
    dialed: HashMap<(IpAddr, String), u64>,
}

impl Quotas {
    fn allow(&mut self, asker: &str, now: u64) -> bool {
        if now.saturating_sub(self.window) >= HOUR {
            self.window = now;
            self.total = 0;
            self.per_asker.clear();
        }
        let n = self.per_asker.entry(asker.to_owned()).or_insert(0);
        if *n >= QUOTA_PER_ASKER || self.total >= QUOTA_TOTAL {
            return false;
        }
        *n += 1;
        self.total += 1;
        true
    }

    fn may_dial(&mut self, ip: IpAddr, hash: &str, now: u64) -> bool {
        self.dialed
            .retain(|_, at| now.saturating_sub(*at) < DIAL_EVERY);
        let key = (ip, hash.to_owned());
        if self.dialed.contains_key(&key) {
            return false;
        }
        self.dialed.insert(key, now);
        true
    }
}

fn quotas() -> &'static Mutex<Quotas> {
    static Q: OnceLock<Mutex<Quotas>> = OnceLock::new();
    Q.get_or_init(Mutex::default)
}

/// Lit `hash=<40 hex>` et `port=` (facultatif) de la requête.
fn parse_query(query: &str) -> Option<(String, Option<u16>)> {
    let mut hash = None;
    let mut port = None;
    for pair in query.split('&') {
        match pair.split_once('=') {
            Some(("hash", v)) if v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit()) => {
                hash = Some(v.to_ascii_lowercase());
            }
            Some(("port", v)) => port = v.parse::<u16>().ok().filter(|p| *p != 0),
            _ => {}
        }
    }
    Some((hash?, port))
}

/// Répond à `GET /v1/partage?hash=<empreinte>&port=<port>` ; rend la
/// requête si elle ne le concerne pas.
pub fn handle(request: Request, enabled: bool) -> Option<Request> {
    let Some(query) = request.url().strip_prefix("/v1/partage?") else {
        return Some(request);
    };
    let json = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    let no = || Response::from_string("{}").with_status_code(404);
    let (Some((hash, their_port)), true) = (parse_query(query), enabled) else {
        let _ = request.respond(no().with_header(json));
        return None;
    };
    let asker = crate::quic::provenance(request.remote_addr());
    let now = now();
    let allowed = quotas().lock().is_ok_and(|mut q| q.allow(&asker, now));
    if !allowed {
        let busy = Response::from_string("{}").with_status_code(429);
        let _ = request.respond(busy.with_header(json));
        return None;
    }
    let Some(engine) = ENGINE.get() else {
        let _ = request.respond(no().with_header(json));
        return None;
    };
    let response = match engine.sharing_port(&hash) {
        Some(port) => {
            // On se connecte aussi au demandeur, à son adresse réelle.
            let back = their_port.and_then(|p| {
                let ip =
                    crate::quic::ip_of_origin(request.remote_addr()).filter(|ip| dialable(*ip))?;
                let ok = quotas()
                    .lock()
                    .is_ok_and(|mut q| q.may_dial(ip, &hash, now));
                ok.then(|| SocketAddr::new(ip, p))
            });
            if let Some(addr) = back {
                engine.add_peers(&hash, &[addr]);
            }
            let body = serde_json::to_string(&Yes { port }).unwrap_or_default();
            Response::from_string(body)
        }
        None => no(),
    };
    let _ = request.respond(response.with_header(json));
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    const H: &str = "0123456789abcdef0123456789abcdef01234567";

    #[test]
    fn reads_the_request() {
        assert_eq!(
            parse_query(&format!("hash={H}&port=6881")),
            Some((H.to_owned(), Some(6881)))
        );
        assert_eq!(
            parse_query(&format!("hash={}", H.to_uppercase())),
            Some((H.to_owned(), None))
        );
        assert_eq!(
            parse_query(&format!("hash={H}&port=0")),
            Some((H.to_owned(), None))
        );
        assert_eq!(parse_query("hash=zz&port=1"), None);
        assert_eq!(parse_query("port=1"), None);
    }

    #[test]
    fn waits_then_spaces_out_requests() {
        let mut p = Planning::default();
        let w = vec![H.to_owned()];
        assert_eq!(p.next(&w, 1_000), None, "pas avant 2 minutes");
        assert_eq!(p.next(&w, 1_000 + ASK_AFTER), Some(H.to_owned()));
        assert_eq!(
            p.next(&w, 1_000 + ASK_AFTER + 60),
            None,
            "15 minutes entre deux"
        );
        assert_eq!(
            p.next(&w, 1_000 + ASK_AFTER + ASK_EVERY),
            Some(H.to_owned())
        );
        // Un torrent qui a trouvé quelqu'un repart de zéro.
        assert_eq!(p.next(&[], 5_000), None);
        assert_eq!(p.next(&w, 5_000), None);
    }

    #[test]
    fn oldest_goes_first() {
        let mut p = Planning::default();
        let a = "a".repeat(40);
        let b = "b".repeat(40);
        let w = vec![a.clone(), b.clone()];
        assert_eq!(p.next(&w, 0), None);
        let first = p.next(&w, ASK_AFTER).unwrap();
        let second = p.next(&w, ASK_AFTER + 60).unwrap();
        assert_ne!(first, second);
    }

    #[test]
    fn quotas_per_requester_and_spaced_connections() {
        let mut q = Quotas::default();
        for _ in 0..QUOTA_PER_ASKER {
            assert!(q.allow("iroh:x", 10));
        }
        assert!(!q.allow("iroh:x", 10));
        assert!(
            q.allow("iroh:y", 10),
            "un autre demandeur a son propre quota"
        );
        assert!(q.allow("iroh:x", 10 + HOUR), "nouvelle heure");
        let ip: IpAddr = "203.0.113.5".parse().unwrap();
        assert!(q.may_dial(ip, H, 0));
        assert!(!q.may_dial(ip, H, 60));
        assert!(q.may_dial(ip, H, DIAL_EVERY));
    }

    #[test]
    fn reachable_addresses() {
        assert!(dialable("203.0.113.5".parse().unwrap()));
        assert!(dialable("192.168.1.20".parse().unwrap()));
        assert!(!dialable("127.0.0.1".parse().unwrap()));
        assert!(!dialable("0.0.0.0".parse().unwrap()));
        assert!(!dialable("fe80::1".parse().unwrap()));
        assert!(dialable("2001:db8::1".parse().unwrap()));
    }
}
