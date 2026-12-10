//! Search among the other Veldra instances.
//!
//! When a search finds few listings on this PC, the UI asks
//! the service to put the question to about twenty connected Veldra instances.
//! Each answers with at most `MAX_RESULTS` signed listings, taken from what
//! it already passes on when polled (never its personal sources). The
//! listings received go through the same check as polling (signature,
//! per-key quota, see `peers::admit`), enter the catalog with the origin
//! "peer", and the UI reruns its search.
//!
//! Anti-abuse limits:
//! - server side, `PER_ADDRESS` searches per minute and per requester
//!   (its IP address, or its verified Iroh id when the request
//!   arrives through the tunnel), and `GLOBAL` overall; beyond that, a 429 answer;
//! - requester side, one remote search at a time, at most one every
//!   `MIN_GAP`, and the same question is not asked again before `REPEAT`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Request, Response};
use veldra_core::listing::{Category, Listing};
use veldra_core::settings::Settings;

use crate::catalogue::{Catalogue, Readers};
use crate::peers::PeerList;

/// Listings at most in one answer.
pub const MAX_RESULTS: u32 = 100;
/// Veldra instances queried at most for one search.
pub const MAX_PEERS: usize = 20;
/// Maximum length of a question (in characters).
const MAX_QUERY: usize = 100;
const PER_ADDRESS: usize = 10;
const GLOBAL: usize = 120;
const WINDOW: Duration = Duration::from_secs(60);
const PEER_TIMEOUT: Duration = Duration::from_secs(6);
/// Total wait at most, peer answers included: beyond that, the
/// search hands control back even if a peer or the catalog drags.
const DEADLINE: Duration = Duration::from_secs(7);
/// Additional wait at most, to let the already received listings in.
/// The rest then enters in the background (`Outcome::pending`).
const ADMIT_WAIT: Duration = Duration::from_secs(2);
const MIN_GAP: Duration = Duration::from_secs(3);
const REPEAT: Duration = Duration::from_secs(2 * 60);
/// Maximum size of an answer: 100 listings with their thumbnail.
const MAX_BYTES: usize = 8 * 1024 * 1024;

static READERS: OnceLock<Readers> = OnceLock::new();

/// Read connections reserved for the searches of other Veldra instances: they
/// never take those of the UI.
pub fn init(readers: Readers) {
    let _ = READERS.set(readers);
}

/// Read connections for the requests of other Veldra instances (see `init`).
pub fn readers() -> Option<&'static Readers> {
    READERS.get()
}

/// Answer of a Veldra to a search.
#[derive(Serialize, Deserialize, Default)]
struct Answer {
    #[serde(rename = "fiches")]
    listings: Vec<Listing>,
    /// Proof of work stamps of the listing keys (see `quotas`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(rename = "cles")]
    keys: BTreeMap<String, u64>,
}

// ---------------------------------------------------------------- server

/// Who asks the question: an IP address (direct HTTP path) or an Iroh
/// peer (id verified by the tunnel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Caller {
    Address(IpAddr),
    Peer([u8; 32]),
}

impl Caller {
    /// Requester of a request received by the listing server. All
    /// requests arrive from 127.0.0.1 (front door or Iroh tunnel):
    /// the real origin is the one noted by `quic::front`.
    fn of(request: &Request) -> Option<Self> {
        match crate::quic::front::origin(request.remote_addr())? {
            crate::quic::front::Origin::Direct(a) if !a.ip().is_loopback() => {
                Some(Self::Address(a.ip()))
            }
            crate::quic::front::Origin::Direct(_) => None,
            crate::quic::front::Origin::Iroh(id) => Some(Self::Peer(id)),
        }
    }
}

/// Sliding windows of the received searches.
#[derive(Default)]
struct Limiter {
    all: VecDeque<Instant>,
    by_address: HashMap<Caller, VecDeque<Instant>>,
}

impl Limiter {
    fn allow(&mut self, from: Option<Caller>, now: Instant) -> bool {
        let expired = |q: &mut VecDeque<Instant>| {
            while q.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
                q.pop_front();
            }
        };
        expired(&mut self.all);
        self.by_address.retain(|_, q| {
            expired(q);
            !q.is_empty()
        });
        if self.all.len() >= GLOBAL {
            return false;
        }
        if let Some(ip) = from {
            let q = self.by_address.entry(ip).or_default();
            if q.len() >= PER_ADDRESS {
                return false;
            }
            q.push_back(now);
        }
        self.all.push_back(now);
        true
    }
}

fn limiter() -> &'static Mutex<Limiter> {
    static LIMITER: OnceLock<Mutex<Limiter>> = OnceLock::new();
    LIMITER.get_or_init(Default::default)
}

/// Question read from the address `/v1/recherche?q=...&cat=...`.
fn parse(url: &str) -> Option<(String, Option<Category>)> {
    let query = url.strip_prefix("/v1/recherche?")?;
    let mut q = None;
    let mut cat = None;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "q" => q = Some(v.into_owned()),
            "cat" => cat = Category::parse(&v),
            _ => {}
        }
    }
    let q = q?.trim().to_owned();
    (q.chars().count() >= 2 && q.chars().count() <= MAX_QUERY).then_some((q, cat))
}

/// Answers the searches of other Veldra instances; returns the request if it does not
/// concern them. `enabled`: exchange with peers is enabled.
pub fn handle(request: Request, enabled: bool) -> Option<Request> {
    if !request.url().starts_with("/v1/recherche?") {
        return Some(request);
    }
    let json = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let reply = |request: Request, code: u16, body: String| {
        let _ = request.respond(
            Response::from_string(body)
                .with_status_code(code)
                .with_header(json.clone()),
        );
    };
    let Some(readers) = READERS.get().filter(|_| enabled) else {
        reply(request, 404, "{}".into());
        return None;
    };
    let Some((query, category)) = parse(request.url()) else {
        reply(request, 400, "{}".into());
        return None;
    };
    let from = Caller::of(&request);
    let allowed = limiter()
        .lock()
        .map(|mut l| l.allow(from, Instant::now()))
        .unwrap_or(false);
    if !allowed {
        reply(request, 429, "{}".into());
        return None;
    }
    let answer = {
        let cat = readers.heavy();
        let listings = cat
            .search_public(&query, category, MAX_RESULTS)
            .unwrap_or_default();
        let keys = cat.key_works_for(listings.iter().map(|f| f.body.publisher.as_str()));
        Answer { listings, keys }
    };
    reply(
        request,
        200,
        serde_json::to_string(&answer).unwrap_or_default(),
    );
    None
}

// ---------------------------------------------------------------- requester

/// Outcome of a remote search, for the UI.
#[derive(Serialize, Default, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Veldra instances queried.
    pub asked: usize,
    /// Veldra instances that answered.
    pub answered: usize,
    /// New listings entered into the catalog.
    pub added: usize,
    /// Some received listings are still entering the catalog, in the background.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// No search: exchange cut, too early, or already asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<&'static str>,
}

#[derive(Default)]
struct Recent {
    last: Option<Instant>,
    asked: HashMap<String, Instant>,
}

fn recent() -> &'static Mutex<Recent> {
    static RECENT: OnceLock<Mutex<Recent>> = OnceLock::new();
    RECENT.get_or_init(Default::default)
}

/// Only one remote search at a time.
fn running() -> &'static Mutex<()> {
    static RUNNING: OnceLock<Mutex<()>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// True if this question can go out now (and records it as asked).
fn may_ask(key: &str, now: Instant) -> Result<(), &'static str> {
    let mut r = recent().lock().map_err(|_| "occupe")?;
    if r.last.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
        return Err("trop-tot");
    }
    r.asked.retain(|_, t| now.duration_since(*t) < REPEAT);
    if r.asked.contains_key(key) {
        return Err("deja-posee");
    }
    r.last = Some(now);
    r.asked.insert(key.to_owned(), now);
    Ok(())
}

/// Asks the question to the connected Veldra instances and lets the received listings in.
/// Hands control back within `DEADLINE` + `ADMIT_WAIT` at most, whatever happens.
pub fn ask(
    peers: &PeerList,
    catalogue: &Arc<Mutex<Catalogue>>,
    settings: &RwLock<Settings>,
    query: &str,
    category: Option<Category>,
) -> Outcome {
    let query = query.trim();
    if !settings.read().map(|s| s.sources.peers).unwrap_or(false) {
        return skipped("echange-coupe");
    }
    let count = query.chars().count();
    if !(2..=MAX_QUERY).contains(&count) {
        return skipped("question");
    }
    let key = format!(
        "{}\u{0}{}",
        query.to_lowercase(),
        category.map(Category::as_str).unwrap_or_default()
    );
    let Ok(_running) = running().try_lock() else {
        return skipped("occupe");
    };
    if let Err(why) = may_ask(&key, Instant::now()) {
        return skipped(why);
    }
    let mut list = crate::peers::usable(peers);
    shuffle(&mut list);
    list.truncate(MAX_PEERS);
    let addresses: Vec<String> = list.iter().map(|p| p.to_string()).collect();
    ask_addresses(&addresses, catalogue, query, category)
}

fn skipped(why: &'static str) -> Outcome {
    Outcome {
        skipped: Some(why),
        ..Default::default()
    }
}

/// Queries `addresses`. The answers are awaited on a separate
/// async runtime, created for the occasion: a saturated main runtime
/// (Iroh, torrents) can no longer block the search, which used to leave it
/// "busy" for minutes. The received listings enter the catalog
/// on a separate thread, as the answers come in: the UI sees them arrive.
fn ask_addresses(
    addresses: &[String],
    catalogue: &Arc<Mutex<Catalogue>>,
    query: &str,
    category: Option<Category>,
) -> Outcome {
    let mut outcome = Outcome {
        asked: addresses.len(),
        ..Default::default()
    };
    if addresses.is_empty() {
        return outcome;
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return outcome;
    };
    let Ok(client) =
        rt.block_on(async { crate::safe_http::peer_client(PEER_TIMEOUT, Duration::from_secs(3)) })
    else {
        return outcome;
    };
    let mut path = url::form_urlencoded::Serializer::new(String::new());
    path.append_pair("q", query);
    if let Some(c) = category {
        path.append_pair("cat", c.as_str());
    }
    let path = path.finish();

    // Entry into the catalog, on its own thread.
    let (answers, inbox) = std::sync::mpsc::channel::<Answer>();
    let (finished, done) = std::sync::mpsc::channel::<()>();
    let added = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let (catalogue, daily, added) = (catalogue.clone(), crate::peers::daily(), added.clone());
        let spawned = std::thread::Builder::new()
            .name("recherche-admission".into())
            .spawn(move || {
                for mut answer in inbox {
                    answer.listings.truncate(MAX_RESULTS as usize);
                    let n = crate::peers::admit(&catalogue, &daily, &answer.listings, &answer.keys)
                        .unwrap_or(0);
                    added.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
                let _ = finished.send(());
            });
        if spawned.is_err() {
            return outcome;
        }
    }

    outcome.answered = rt.block_on(async {
        let mut tasks = tokio::task::JoinSet::new();
        for address in addresses {
            let (client, url) = (
                client.clone(),
                format!("http://{address}/v1/recherche?{path}"),
            );
            tasks.spawn(async move {
                tokio::time::timeout(PEER_TIMEOUT, fetch(&client, &url))
                    .await
                    .ok()
                    .and_then(Result::ok)
            });
        }
        let mut answered = 0;
        let _ = tokio::time::timeout(DEADLINE, async {
            while let Some(done) = tasks.join_next().await {
                if let Ok(Some(answer)) = done {
                    answered += 1;
                    let _ = answers.send(answer);
                }
            }
        })
        .await;
        tasks.abort_all();
        answered
    });
    drop(answers);
    drop(rt);
    outcome.pending = done.recv_timeout(ADMIT_WAIT).is_err();
    outcome.added = added.load(std::sync::atomic::Ordering::Relaxed);
    outcome
}

async fn fetch(client: &reqwest::Client, url: &str) -> anyhow::Result<Answer> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_BYTES, "réponse trop lourde");
    }
    Ok(serde_json::from_slice(&raw)?)
}

/// Shuffle (Fisher-Yates): each search queries other Veldra instances.
fn shuffle<T>(list: &mut [T]) {
    use rand_core::RngCore;
    for i in (1..list.len()).rev() {
        let j = (rand_core::OsRng.next_u32() as usize) % (i + 1);
        list.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_http::Server;

    #[test]
    fn question_is_read_and_bounded() {
        assert_eq!(
            parse("/v1/recherche?q=le+grand+bleu&cat=film"),
            Some(("le grand bleu".into(), Some(Category::Film)))
        );
        assert_eq!(
            parse("/v1/recherche?q=%C3%A9t%C3%A9"),
            Some(("été".into(), None))
        );
        assert_eq!(parse("/v1/recherche?q=a"), None);
        assert_eq!(parse(&format!("/v1/recherche?q={}", "a".repeat(101))), None);
        assert_eq!(parse("/v1/recherche?cat=film"), None);
    }

    #[test]
    fn per_address_and_global_limit_holds() {
        let mut l = Limiter::default();
        let t = Instant::now();
        let a = Caller::Address("203.0.113.1".parse().unwrap());
        for _ in 0..PER_ADDRESS {
            assert!(l.allow(Some(a), t));
        }
        assert!(!l.allow(Some(a), t));
        assert!(l.allow(Some(Caller::Address("203.0.113.2".parse().unwrap())), t));
        // Each Iroh peer has its own window, even if they all go through
        // the same local tunnel.
        let p = Caller::Peer([7; 32]);
        for _ in 0..PER_ADDRESS {
            assert!(l.allow(Some(p), t));
        }
        assert!(!l.allow(Some(p), t));
        assert!(l.allow(Some(Caller::Peer([8; 32])), t));
        // A minute later, the window is free.
        assert!(l.allow(Some(a), t + WINDOW));
        let mut g = Limiter::default();
        for _ in 0..GLOBAL {
            assert!(g.allow(None, t));
        }
        assert!(!g.allow(None, t));
    }

    #[test]
    fn same_question_is_not_asked_again_right_away() {
        let t = Instant::now() + Duration::from_secs(3600);
        assert_eq!(may_ask("essai-unique", t), Ok(()));
        assert_eq!(
            may_ask("autre-question", t + Duration::from_secs(1)),
            Err("trop-tot")
        );
        assert_eq!(may_ask("essai-unique", t + MIN_GAP), Err("deja-posee"));
        assert_eq!(may_ask("autre-question", t + MIN_GAP * 2), Ok(()));
    }

    /// A request that went through the Iroh tunnel is counted for its peer, not
    /// for 127.0.0.1.
    #[test]
    fn requester_is_the_iroh_peer_not_the_tunnel() {
        use tokio::io::AsyncWriteExt;
        let server = Server::http("127.0.0.1:0").unwrap();
        let internal = server.server_addr().to_ip().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let id = [42u8; 32];
        let caller = rt.block_on(async {
            let (mut stream, _noted) = crate::quic::front::connect_internal(
                internal,
                crate::quic::front::Origin::Iroh(id),
            )
            .await
            .unwrap();
            stream
                .write_all(b"GET /v1/recherche?q=essai HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let request = server.recv().unwrap();
            Caller::of(&request)
        });
        assert_eq!(caller, Some(Caller::Peer(id)));
    }

    /// One Veldra serves its listings; another finds them through the search.
    #[test]
    fn a_veldra_finds_the_listings_of_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.sqlite3");
        let a = Catalogue::open(&path).unwrap();
        crate::testdata::seed(&a).unwrap();
        let (_, sample) = a.since(0, 1).unwrap().remove(0);
        let word = sample
            .body
            .title
            .split(|ch: char| !ch.is_alphanumeric())
            .find(|w| w.chars().count() > 3)
            .unwrap()
            .to_owned();
        init(Readers::open(&path).unwrap());

        let server = Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_string();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                if let Some(other) = handle(request, true) {
                    let _ = other.respond(Response::empty(404));
                }
            }
        });

        let b = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        let outcome = ask_addresses(&[addr.clone(), "127.0.0.1:9".into()], &b, &word, None);
        assert_eq!(outcome.asked, 2);
        assert_eq!(outcome.answered, 1);
        assert!(outcome.added >= 1);
        assert!(b.lock().unwrap().contains(&sample.id()).unwrap());
        // Retried: nothing new, nothing duplicated.
        let again = ask_addresses(&[addr], &b, &word, None);
        assert_eq!(again.added, 0);
    }
}
