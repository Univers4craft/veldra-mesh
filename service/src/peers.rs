//! Listing exchange between Veldra Mesh users.
//!
//! Each service opens a small public read-only server that provides
//! its transmissible listings (Archive.org, shares, received listings; never
//! those from personal sources). The DHT node announces this port at the day's
//! rendezvous point; the others are found there and asked for their
//! recent listings. Every received listing is verified (signature) before entering
//! the catalog, with the origin "peer". The sources each user proposes
//! go through the same path (see `proposals`).

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Response, Server};
use veldra_core::complement::Complement;
use veldra_core::listing::Listing;
use veldra_core::review::Review;
use veldra_core::settings::Settings;

use crate::catalogue::{source_key, Catalogue};
use crate::messaging::Messaging;
use crate::proposals::Proposals;
use crate::quotas::Daily;

pub const ORIGIN: &str = "pair";
const PAGE: u32 = 40;
/// Pages of 40 listings taken at each survey and per peer: enough to
/// receive a large catalog at once rather than in slices of 400.
const MAX_PAGES: u32 = 250;
const MAX_PEERS: usize = 50;
const MAX_PAGE_BYTES: usize = 32 * 1024 * 1024;
/// Threads answering in parallel on the public server. tiny_http has no
/// write timeout: a peer that stops reading (closed TCP window)
/// blocks forever the thread answering it. With a single thread, the whole
/// server froze: no more presence exchanged, so nobody left in
/// the Mesh or in the chat, while the DHT still saw the peers.
const SERVER_WORKERS: usize = 16;
/// Pending peer requests beyond which we answer "busy".
const SERVER_QUEUE: usize = 64;
const PULL_EVERY: Duration = Duration::from_secs(10 * 60);
const FIRST_PULL_AFTER: Duration = Duration::from_secs(90);

/// Last request received from the Internet on the listing server (seconds).
static LAST_INBOUND: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
const INBOUND_FRESH: u64 = 30 * 60;

/// True if an Internet peer reached this PC less than 30 minutes ago:
/// direct proof that the ports are open.
pub fn inbound_recently() -> bool {
    let last = LAST_INBOUND.load(std::sync::atomic::Ordering::Relaxed);
    last > 0 && crate::import::text::now().saturating_sub(last) < INBOUND_FRESH
}

fn note_inbound(from: Option<&std::net::SocketAddr>) {
    if let Some(std::net::SocketAddr::V4(a)) = from {
        if veldra_core::network::is_public_ipv4(*a.ip()) {
            LAST_INBOUND.store(
                crate::import::text::now(),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
}

/// Time (seconds) of the next survey of the peers' catalogs.
static NEXT_PULL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub fn next_pull() -> u64 {
    NEXT_PULL.load(std::sync::atomic::Ordering::Relaxed)
}

fn plan_pull(after: Duration) {
    NEXT_PULL.store(
        crate::import::text::now() + after.as_secs(),
        std::sync::atomic::Ordering::Relaxed,
    );
}

/// Other Veldra services seen at the rendezvous (filled by the DHT node).
pub type PeerList = Arc<RwLock<Vec<SocketAddrV4>>>;

#[derive(Serialize, Deserialize)]
struct Page {
    #[serde(rename = "fiches")]
    listings: Vec<Listing>,
    /// Cursor to request again for the rest.
    next: i64,
    more: bool,
    /// Proof-of-work stamps of the page's keys (see `quotas`).
    /// Absent from older versions: the key then gets the small quota.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(rename = "cles")]
    keys: BTreeMap<String, u64>,
}

/// Page of TMDB complements (see `veldra_core::complement`).
#[derive(Serialize, Deserialize)]
struct ComplementPage {
    complements: Vec<Complement>,
    next: i64,
    more: bool,
}

/// Page of reviews (`GET /v1/avis?apres=`), revocations included.
#[derive(Serialize, Deserialize)]
struct ReviewPage {
    #[serde(rename = "avis")]
    reviews: Vec<Review>,
    next: i64,
    more: bool,
}

/// Starts the listing server and the retrieval from peers. Returns
/// the local address of the server (to plug behind the public port).
#[allow(clippy::too_many_arguments)]
pub fn start(
    port: u16,
    rt: tokio::runtime::Handle,
    catalogue: Arc<Mutex<Catalogue>>,
    settings: Arc<RwLock<Settings>>,
    peers: PeerList,
    proposals: Arc<Proposals>,
    messaging: Arc<Messaging>,
    updater: Arc<crate::update::Updater>,
    creator_mail: Arc<crate::creator_mail::CreatorMail>,
    shop: Arc<crate::shop::Shop>,
) -> Option<std::net::SocketAddr> {
    // The server only listens on this PC: the front door of the public port
    // (`quic::front`) and the Iroh streams pass requests to it.
    let _ = port;
    let mut internal = None;
    match Server::http((Ipv4Addr::LOCALHOST, 0)) {
        Ok(server) => {
            // Sous Unix, tiny_http connaît aussi les sockets Unix.
            internal = match server.server_addr() {
                tiny_http::ListenAddr::IP(addr) => Some(addr),
                #[allow(unreachable_patterns)]
                _ => None,
            };
            let server = bounded(server);
            for i in 0..SERVER_WORKERS {
                let (server, c, s, p) = (
                    server.clone(),
                    catalogue.clone(),
                    settings.clone(),
                    proposals.clone(),
                );
                let (m, u, mail, b) = (
                    messaging.clone(),
                    updater.clone(),
                    creator_mail.clone(),
                    shop.clone(),
                );
                let _ = std::thread::Builder::new()
                    .name(format!("fiches-publiques-{i}"))
                    .spawn(move || serve(server, c, s, p, m, u, mail, b));
            }
        }
        Err(e) => eprintln!("listing server unavailable : {e}"),
    }
    rt.spawn(pull_loop(catalogue, settings, peers, proposals, shop));
    internal
}

/// A bounded queue between reception and the threads: when peers
/// ask faster than we answer, the surplus gets "busy" right
/// away instead of keeping its connection open (thousands piled up
/// until open files ran out).
type Queue = Arc<Mutex<std::sync::mpsc::Receiver<tiny_http::Request>>>;

fn bounded(server: Server) -> Queue {
    let (tx, rx) = std::sync::mpsc::sync_channel::<tiny_http::Request>(SERVER_QUEUE);
    let _ = std::thread::Builder::new()
        .name("fiches-reception".into())
        .spawn(move || {
            for request in server.incoming_requests() {
                match tx.try_send(request) {
                    Ok(()) => {}
                    Err(std::sync::mpsc::TrySendError::Full(request)) => {
                        let _ = request.respond(
                            tiny_http::Response::from_string("occupé").with_status_code(503),
                        );
                    }
                    Err(std::sync::mpsc::TrySendError::Disconnected(_)) => return,
                }
            }
        });
    Arc::new(Mutex::new(rx))
}

/// Next peer request from the bounded queue.
fn next_request(
    rx: &Mutex<std::sync::mpsc::Receiver<tiny_http::Request>>,
) -> Result<tiny_http::Request, ()> {
    rx.lock().map_err(|_| ())?.recv().map_err(|_| ())
}

fn enabled(settings: &RwLock<Settings>) -> bool {
    settings.read().map(|s| s.sources.peers).unwrap_or(false)
}

#[allow(clippy::too_many_arguments)]
fn serve(
    server: Queue,
    catalogue: Arc<Mutex<Catalogue>>,
    settings: Arc<RwLock<Settings>>,
    proposals: Arc<Proposals>,
    messaging: Arc<Messaging>,
    updater: Arc<crate::update::Updater>,
    creator_mail: Arc<crate::creator_mail::CreatorMail>,
    shop: Arc<crate::shop::Shop>,
) {
    let json = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    // A relay announces itself (anonymously) to appear in the others' Mesh.
    let own = crate::relay::active().then(|| crate::seen_relays::own_id(messaging.node_hex()));
    if let Some(id) = &own {
        crate::seen_relays::set_own(id.clone());
    }
    let relay = own.and_then(|id| Header::from_bytes(crate::seen_relays::HEADER, id).ok());
    while let Ok(request) = next_request(&server) {
        let direct = match crate::quic::front::origin(request.remote_addr()) {
            Some(crate::quic::front::Origin::Direct(from)) => Some(from),
            _ => None,
        };
        note_inbound(direct.as_ref());
        // A relay that came to survey our listings announces itself through the same header
        // (read only on the listings route; a single relay per address).
        if request.url().starts_with("/v1/fiches?") {
            let header = request
                .headers()
                .iter()
                .find(|h| h.field.equiv(crate::seen_relays::HEADER));
            if let (Some(h), Some(from)) = (header, direct) {
                crate::seen_relays::seen(h.value.as_str(), from.ip(), crate::import::text::now());
            }
        }
        let Some(request) = crate::quic::handle(request) else {
            continue;
        };
        let Some(request) = crate::update::public::handle(&updater, request) else {
            continue;
        };
        let Some(request) = crate::creator_mail::handle(&creator_mail, request) else {
            continue;
        };
        let Some(request) = crate::shop::public::handle(&shop, request, enabled(&settings)) else {
            continue;
        };
        let Some(request) = crate::peer_search::handle(request, enabled(&settings)) else {
            continue;
        };
        let Some(request) = crate::health::handle(request, enabled(&settings)) else {
            continue;
        };
        let Some(request) = crate::sharers::handle(request, enabled(&settings)) else {
            continue;
        };
        let Some(mut request) = crate::home::public::handle(request, enabled(&settings)) else {
            continue;
        };
        if let Some(response) = crate::messaging::public::handle(&messaging, &mut request) {
            let _ = request.respond(response);
            continue;
        }
        if request.url() == "/v1/sources" && enabled(&settings) {
            let mine = settings
                .read()
                .map(|s| proposals.mine(&s))
                .unwrap_or_default();
            let body = serde_json::to_string(&mine).unwrap_or_default();
            let _ = request.respond(Response::from_string(body).with_header(json.clone()));
            continue;
        }
        let complements_since = request
            .url()
            .strip_prefix("/v1/complements?apres=")
            .and_then(|v| v.parse::<i64>().ok());
        if let Some(since) = complements_since.filter(|_| enabled(&settings)) {
            let list = catalogue
                .lock()
                .ok()
                .and_then(|c| c.complements_since(since, PAGE + 1).ok())
                .unwrap_or_default();
            let more = list.len() > PAGE as usize;
            let list: Vec<(i64, Complement)> = list.into_iter().take(PAGE as usize).collect();
            let page = ComplementPage {
                next: list.last().map(|(row, _)| *row).unwrap_or(since),
                complements: list.into_iter().map(|(_, c)| c).collect(),
                more,
            };
            let body = serde_json::to_string(&page).unwrap_or_default();
            let _ = request.respond(Response::from_string(body).with_header(json.clone()));
            continue;
        }
        let reviews_since = request
            .url()
            .strip_prefix("/v1/avis?apres=")
            .and_then(|v| v.parse::<i64>().ok());
        if let Some(since) = reviews_since.filter(|_| enabled(&settings)) {
            let list = catalogue
                .lock()
                .ok()
                .and_then(|c| c.reviews_since(since, PAGE + 1).ok())
                .unwrap_or_default();
            let more = list.len() > PAGE as usize;
            let list: Vec<(i64, Review)> = list.into_iter().take(PAGE as usize).collect();
            let page = ReviewPage {
                next: list.last().map(|(row, _)| *row).unwrap_or(since),
                reviews: list.into_iter().map(|(_, r)| r).collect(),
                more,
            };
            let body = serde_json::to_string(&page).unwrap_or_default();
            let _ = request.respond(Response::from_string(body).with_header(json.clone()));
            continue;
        }
        let since = request
            .url()
            .strip_prefix("/v1/fiches?apres=")
            .and_then(|v| v.parse::<i64>().ok());
        let response = match since {
            Some(since) if enabled(&settings) => {
                let (listings, keys) = catalogue
                    .lock()
                    .ok()
                    .map(|c| {
                        let listings = c.since(since, PAGE + 1).unwrap_or_default();
                        let keys = c.key_works_for(
                            listings
                                .iter()
                                .take(PAGE as usize)
                                .map(|(_, f)| f.body.publisher.as_str()),
                        );
                        (listings, keys)
                    })
                    .unwrap_or_default();
                let more = listings.len() > PAGE as usize;
                let listings: Vec<(i64, Listing)> =
                    listings.into_iter().take(PAGE as usize).collect();
                let next = listings.last().map(|(row, _)| *row).unwrap_or(since);
                let page = Page {
                    listings: listings.into_iter().map(|(_, f)| f).collect(),
                    next,
                    more,
                    keys,
                };
                let mut response =
                    Response::from_string(serde_json::to_string(&page).unwrap_or_default())
                        .with_header(json.clone());
                if let Some(h) = &relay {
                    response.add_header(h.clone());
                }
                response
            }
            _ => Response::from_string("{}")
                .with_status_code(404)
                .with_header(json.clone()),
        };
        let _ = request.respond(response);
    }
}

async fn pull_loop(
    catalogue: Arc<Mutex<Catalogue>>,
    settings: Arc<RwLock<Settings>>,
    peers: PeerList,
    proposals: Arc<Proposals>,
    shop: Arc<crate::shop::Shop>,
) {
    let Ok(client) = crate::safe_http::peer_client(Duration::from_secs(20), Duration::from_secs(5))
    else {
        return;
    };
    // Last date received from each peer, to ask only for what follows.
    let mut seen: HashMap<SocketAddrV4, (i64, i64, i64)> = HashMap::new();
    let daily = daily();
    plan_pull(FIRST_PULL_AFTER);
    crate::disk_sleep::pause(FIRST_PULL_AFTER).await;
    loop {
        // Disk sleep: survey only during sessions.
        let busy = crate::disk_sleep::busy();
        if enabled(&settings) {
            // Stamps of our own keys, before serving their listings.
            let own = catalogue.clone();
            let _ = tokio::task::spawn_blocking(move || crate::quotas::refresh_own(&own)).await;
            let list = usable(&peers);
            let mut tasks = tokio::task::JoinSet::new();
            for peer in list.into_iter().take(MAX_PEERS) {
                let (since, since_c, since_r) = seen.get(&peer).copied().unwrap_or((0, 0, 0));
                let (client, catalogue) = (client.clone(), catalogue.clone());
                let (proposals, shop) = (proposals.clone(), shop.clone());
                let daily = daily.clone();
                tasks.spawn(async move {
                    let last = pull(&client, &catalogue, &daily, peer, since).await;
                    // Complements after the listings they complete.
                    let last_c = pull_complements(&client, &catalogue, peer, since_c).await;
                    let last_r = pull_reviews(&client, &catalogue, peer, since_r).await;
                    if let Ok(list) =
                        fetch_json(&client, &format!("http://{peer}/v1/sources")).await
                    {
                        proposals.receive(list);
                    }
                    shop.pull_peer(&client, peer).await;
                    crate::home::public::pull(&client, peer).await;
                    (peer, (last, last_c, last_r))
                });
            }
            while let Some(Ok((peer, last))) = tasks.join_next().await {
                seen.insert(peer, last);
            }
            trim(&catalogue, &settings);
            // Sharers' reputation with the received reviews.
            if let Ok(cat) = catalogue.lock() {
                let _ = cat.refresh_reputation(crate::import::text::now());
            }
            shop.after_pull();
        }
        drop(busy);
        plan_pull(PULL_EVERY);
        crate::disk_sleep::pause(PULL_EVERY).await;
    }
}

/// Peers we can reach: public addresses, local network, or
/// alias of a peer reached through Iroh.
pub fn usable(peers: &PeerList) -> Vec<SocketAddrV4> {
    peers
        .read()
        .map(|p| p.clone())
        .unwrap_or_default()
        .into_iter()
        .filter(|p| {
            veldra_core::network::is_public_ipv4(*p.ip())
                || crate::lan::is_lan_peer(*p.ip())
                || crate::quic::is_alias(*p)
        })
        .collect()
}

/// Keeps peer listings within the space reserved by the user.
fn trim(catalogue: &Mutex<Catalogue>, settings: &RwLock<Settings>) {
    let Ok(limit_mb) = settings.read().map(|s| s.cache_limit_mb) else {
        return;
    };
    if let Ok(cat) = catalogue.lock() {
        let _ = cat.trim_peer_cache(u64::from(limit_mb) * 1024 * 1024);
    }
}

/// Retrieves a peer's TMDB complements (verified, bounded, only
/// for known listings) and returns the cursor to resume from.
async fn pull_complements(
    client: &reqwest::Client,
    catalogue: &Mutex<Catalogue>,
    peer: SocketAddrV4,
    mut since: i64,
) -> i64 {
    for _ in 0..MAX_PAGES {
        let url = format!("http://{peer}/v1/complements?apres={since}");
        // A peer of an older version answers 404: nothing to do.
        let Ok(page) = fetch_json::<ComplementPage>(client, &url).await else {
            break;
        };
        since = since.max(page.next);
        let Ok(cat) = catalogue.lock() else {
            return since;
        };
        for c in &page.complements {
            let _ = cat.insert_complement(c);
        }
        drop(cat);
        if !page.more || page.complements.is_empty() {
            break;
        }
    }
    since
}

/// Surveys a peer's reviews after its listings (a review on an
/// unknown listing is ignored).
async fn pull_reviews(
    client: &reqwest::Client,
    catalogue: &Mutex<Catalogue>,
    peer: SocketAddrV4,
    mut since: i64,
) -> i64 {
    for _ in 0..MAX_PAGES {
        let url = format!("http://{peer}/v1/avis?apres={since}");
        // A peer of an older version answers 404: nothing to do.
        let Ok(page) = fetch_json::<ReviewPage>(client, &url).await else {
            break;
        };
        since = since.max(page.next);
        let now = crate::import::text::now();
        let Ok(cat) = catalogue.lock() else {
            return since;
        };
        for r in &page.reviews {
            let _ = cat.insert_review(r, now, false);
        }
        drop(cat);
        if !page.more || page.reviews.is_empty() {
            break;
        }
    }
    since
}

/// Retrieves a peer's listings and returns the cursor to resume from.
/// Each publication key is held to its quota (see `quotas`).
async fn pull(
    client: &reqwest::Client,
    catalogue: &Mutex<Catalogue>,
    daily: &Daily,
    peer: SocketAddrV4,
    mut since: i64,
) -> i64 {
    for _ in 0..MAX_PAGES {
        let url = format!("http://{peer}/v1/fiches?apres={since}");
        let Ok((page, relay)) = fetch_page(client, &url).await else {
            break;
        };
        if let Some(id) = relay {
            crate::seen_relays::seen(&id, IpAddr::V4(*peer.ip()), crate::import::text::now());
        }
        since = since.max(page.next);
        if admit(catalogue, daily, &page.listings, &page.keys).is_err() {
            return since;
        }
        if !page.more || page.listings.is_empty() {
            break;
        }
    }
    since
}

/// Daily quotas per key, shared by the survey and the search among
/// the other Veldra instances (see `peer_search`).
pub(crate) fn daily() -> Arc<Daily> {
    static DAILY: std::sync::OnceLock<Arc<Daily>> = std::sync::OnceLock::new();
    DAILY.get_or_init(Default::default).clone()
}

/// Brings the listings received from a peer into the catalog: signature verified,
/// already known listings ignored, each key held to its quota (see
/// `quotas`). Returns the number of listings added.
pub(crate) fn admit(
    catalogue: &Mutex<Catalogue>,
    daily: &Daily,
    listings: &[Listing],
    keys: &BTreeMap<String, u64>,
) -> Result<usize, ()> {
    if let Ok(cat) = catalogue.lock() {
        // Only the stamps of the received keys: a peer cannot make
        // thousands of rows be written with a single response.
        for (publisher, nonce) in keys {
            if listings.iter().any(|f| &f.body.publisher == publisher) {
                let _ = cat.record_key_work(publisher, *nonce);
            }
        }
    }
    let now = crate::import::text::now();
    let mut added = 0;
    for listing in listings {
        let cat = catalogue.lock().map_err(|_| ())?;
        let known = source_key(listing).is_some_and(|k| cat.has_source(&k).unwrap_or(true))
            || cat.contains(&listing.id()).unwrap_or(true);
        let publisher = &listing.body.publisher;
        if !known && daily.admits(&cat, publisher, now) {
            // `insert` verifies the signature and rejects any invalid listing.
            if cat.insert(listing, ORIGIN).is_ok() {
                daily.accepted(publisher, now);
                crate::arrivals::new_listing();
                added += 1;
            }
        }
    }
    Ok(added)
}

/// A page of listings, with the peer's relay identifier if it is one.
async fn fetch_page(client: &reqwest::Client, url: &str) -> anyhow::Result<(Page, Option<String>)> {
    let mut request = client.get(url);
    if let Some(id) = crate::seen_relays::own() {
        request = request.header(crate::seen_relays::HEADER, id);
    }
    let mut resp = request.send().await?.error_for_status()?;
    let relay = resp
        .headers()
        .get(crate::seen_relays::HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_PAGE_BYTES, "page trop lourde");
    }
    Ok((serde_json::from_slice(&raw)?, relay))
}

pub(crate) async fn fetch_json<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> anyhow::Result<T> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_PAGE_BYTES, "page trop lourde");
    }
    Ok(serde_json::from_slice(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves catalog `a` on a local port, as a peer would.
    fn serve_local(a: Arc<Mutex<Catalogue>>, rt: &tokio::runtime::Runtime) -> SocketAddrV4 {
        let server = Server::http("127.0.0.1:0").unwrap();
        let addr = match server.server_addr() {
            tiny_http::ListenAddr::IP(std::net::SocketAddr::V4(v4)) => v4,
            _ => unreachable!(),
        };
        let settings = Arc::new(RwLock::new(Settings::default()));
        let proposals = Arc::new(Proposals::new(veldra_core::Identity::generate()));
        let messaging = Messaging::in_memory();
        let updater = crate::update::Updater::in_dir(tempfile::tempdir().unwrap().keep());
        let mail = crate::creator_mail::CreatorMail::in_memory();
        let shop = crate::shop::Shop::new(
            tempfile::tempdir().unwrap().keep(),
            veldra_core::Identity::generate(),
            PeerList::default(),
            settings.clone(),
            None,
            rt.handle().clone(),
        );
        std::thread::spawn(move || {
            serve(
                bounded(server),
                a,
                settings,
                proposals,
                messaging,
                updater,
                mail,
                shop,
            )
        });
        addr
    }

    fn runtime() -> tokio::runtime::Runtime {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
    }

    #[test]
    fn key_without_stamp_is_held_to_small_quota() {
        let a = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        crate::testdata::seed(&a.lock().unwrap()).unwrap();
        let b = Mutex::new(Catalogue::in_memory().unwrap());
        let rt = runtime();
        // No `refresh_own`: the key arrives without proof of work.
        let addr = serve_local(a, &rt);
        let client = reqwest::Client::new();
        let daily = Daily::default();
        rt.block_on(pull(&client, &b, &daily, addr, 0));
        let n = b.lock().unwrap().since(0, 1000).unwrap().len() as u64;
        assert_eq!(n, crate::quotas::daily(0));
        // The next day, the key resumes up to its total quota, not beyond.
        let tomorrow = Daily::default();
        rt.block_on(pull(&client, &b, &tomorrow, addr, 0));
        let n = b.lock().unwrap().since(0, 1000).unwrap().len() as u64;
        assert_eq!(n, crate::quotas::total(0));
    }

    #[test]
    fn peer_receives_listings_from_another() {
        let a = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        crate::testdata::seed(&a.lock().unwrap()).unwrap();
        // The peer computes its key's stamp and attaches it to its pages.
        crate::quotas::refresh_own(&a);
        let b = Mutex::new(Catalogue::in_memory().unwrap());
        let rt = runtime();
        let addr = serve_local(a.clone(), &rt);

        let client = reqwest::Client::new();
        let daily = Daily::default();
        let last = rt.block_on(pull(&client, &b, &daily, addr, 0));
        assert!(last > 0);
        let n = |c: &Catalogue| c.since(0, 1000).unwrap().len();
        assert_eq!(n(&b.lock().unwrap()), n(&a.lock().unwrap()));
        // Second pass: nothing new, nothing duplicated.
        assert_eq!(rt.block_on(pull(&client, &b, &daily, addr, last)), last);
        assert_eq!(n(&b.lock().unwrap()), n(&a.lock().unwrap()));
    }

    #[test]
    fn peer_receives_reviews_from_another() {
        use veldra_core::review::{ReviewBody, REVIEW_VERSION};
        let a = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        crate::testdata::seed(&a.lock().unwrap()).unwrap();
        crate::quotas::refresh_own(&a);
        let b = Mutex::new(Catalogue::in_memory().unwrap());
        let rt = runtime();
        let addr = serve_local(a.clone(), &rt);
        let client = reqwest::Client::new();
        // A review written at A, on one of its listings.
        let author = veldra_core::Identity::generate();
        let now = crate::import::text::now();
        {
            let cat = a.lock().unwrap();
            let id = cat.since(0, 1).unwrap()[0].1.id();
            let review = ReviewBody {
                version: REVIEW_VERSION,
                target: cat.review_target(&id).unwrap().unwrap(),
                rating: 4,
                text: "Bonne copie".into(),
                author: author.public_key_hex(),
                author_name: "alice".into(),
                written_at: now,
            }
            .sign(&author)
            .unwrap();
            assert_eq!(cat.insert_review(&review, now, true), Ok(true));
        }
        // Without the listing, B ignores the review; with it, it keeps it.
        assert!(rt.block_on(pull_reviews(&client, &b, addr, 0)) > 0);
        assert!(b.lock().unwrap().reviews_since(0, 10).unwrap().is_empty());
        rt.block_on(pull(&client, &b, &Daily::default(), addr, 0));
        rt.block_on(pull_reviews(&client, &b, addr, 0));
        let got = b.lock().unwrap().reviews_since(0, 10).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1.body.text, "Bonne copie");
    }
}
