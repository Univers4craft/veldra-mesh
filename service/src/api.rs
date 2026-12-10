//! Local API server (see `veldra_core::local_api`).
//!
//! Each route receives and returns JSON. Errors return
//! `{"error": "readable message"}` with an HTTP 4xx/5xx code.

use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tiny_http::{Header, Method, Request, Response, Server};
use veldra_core::local_api::{self, STATUS_PATH};
use veldra_core::settings::Settings;

use crate::catalogue::{Catalogue, SearchQuery};
use crate::import::Importer;
use crate::node::SharedStatus;
use crate::shares::Shares;
use crate::torrent::Engine;

/// Maximum size of a request body.
const MAX_BODY: u64 = 64 * 1024;

pub struct Services {
    pub status: SharedStatus,
    pub catalogue: Arc<Mutex<Catalogue>>,
    /// Interface reads, without waiting for writes.
    pub readers: crate::catalogue::Readers,
    pub engine: Engine,
    pub settings: Arc<RwLock<Settings>>,
    pub importer: Importer,
    pub shares: Shares,
    /// Wakes the TMDB info search (key saved, for example).
    pub wake_enrich: Arc<tokio::sync::Notify>,
    /// Wakes the other info sources (music, books, games, TV).
    pub wake_meta: Arc<tokio::sync::Notify>,
    /// Nicknames reserved on the network.
    pub pseudos: Arc<crate::pseudos::Pseudos>,
    pub proposals: Arc<crate::proposals::Proposals>,
    pub messaging: Arc<crate::messaging::Messaging>,
    pub updater: Arc<crate::update::Updater>,
    /// Letters to the creator kept and passed on by this PC.
    pub creator_mail: Arc<crate::creator_mail::CreatorMail>,
    pub calendar: Arc<crate::calendar::Calendar>,
    pub maker: crate::torrent_maker::Maker,
    pub peers: crate::peers::PeerList,
    pub shop: Arc<crate::shop::Shop>,
    /// Notifications, series tracking, goals, duplicates and requests.
    pub home: Arc<crate::home::Home>,
    /// Torznab API (Prowlarr, Sonarr, Radarr), with its own key.
    pub torznab: Arc<crate::torznab::Torznab>,
    /// Share key: signs the ratings and reviews left on listings.
    pub review_key: Arc<veldra_core::Identity>,
    pub rt: tokio::runtime::Handle,
}

pub(crate) type Reply = Result<serde_json::Value, (u16, String)>;

/// Opens the API. Fails if the port is taken, that is, if another Veldra
/// service is already running.
pub fn bind() -> std::io::Result<Server> {
    // A service already listening on 127.0.0.1 only (old version)
    // does not always prevent listening on 0.0.0.0 (Windows): we first check
    // that nobody answers on this PC.
    let taken = std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::V4(local_api::address()),
        std::time::Duration::from_millis(500),
    )
    .is_ok();
    if taken {
        return Err(std::io::Error::new(
            std::io::ErrorKind::AddrInUse,
            format!("le port {} est déjà pris", local_api::PORT),
        ));
    }
    Server::http(local_api::listen_address()).map_err(std::io::Error::other)
}

/// Request coming from a machine other than this PC.
fn from_elsewhere(request: &Request) -> bool {
    request.remote_addr().is_none_or(|a| {
        let ip = match a.ip() {
            std::net::IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(a.ip(), std::net::IpAddr::V4),
            ip => ip,
        };
        !ip.is_loopback()
    })
}

/// Request coming from elsewhere: only the Torznab search is served, and
/// only if local network access is open and the address is private. Everything
/// else (application token or not) is refused: the private API
/// never leaves this PC.
fn outside_allowed(request: &Request, ready: Option<&Services>) -> bool {
    let Some(services) = ready else {
        return false;
    };
    crate::torznab::Torznab::handles(request.url())
        && request
            .remote_addr()
            .is_some_and(|a| services.torznab.accepts(a.ip()))
}

/// Request queues, each with its own threads: a long request
/// (catalogue list, waiting for the network or the disk) can never
/// occupy the threads of the interface's small requests (opening a listing,
/// the settings), which always stay free.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Small interface requests: answer in a few milliseconds.
    Quick,
    /// Long catalogue reads (list, counters, statistics).
    Catalogue,
    /// Requests that wait for another PC, a server or the disk.
    Waiting,
    /// Catalogue thumbnails: dozens at once per grid.
    Images,
    /// "Watch trailer": a question to TMDB, a few seconds.
    /// Separate queue: a click answers even when the long requests
    /// (search at the other Veldra instances, server…) fill theirs.
    Trailer,
}

/// Threads of each queue.
const QUICK_WORKERS: usize = 8;
const CATALOGUE_WORKERS: usize = 3;
const WAITING_WORKERS: usize = 6;
const IMAGE_WORKERS: usize = 4;
const TRAILER_WORKERS: usize = 2;
/// Requests waiting in a queue beyond which we answer "busy" right
/// away: otherwise the interface, which asks again, piles up thousands
/// of unanswered connections until the open files run out.
const MAX_PENDING: usize = 64;
/// Threads that receive the requests: they answer "are you
/// there?" themselves (`/v1/status`) and pass the rest to the suitable queue.
const FRONT: usize = 2;

/// Figures of the "Scan" tab (see `StatsMemo`).
static SCAN_STATS: crate::catalogue::StatsMemo = crate::catalogue::StatsMemo::new();

/// Queue of a request, from its address.
fn kind(method: &Method, url: &str) -> Kind {
    let path = url.split('?').next().unwrap_or(url);
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    // Searches from Sonarr, Radarr or Prowlarr: long reads.
    if crate::torznab::Torznab::handles(url) {
        return Kind::Catalogue;
    }
    match parts.as_slice() {
        // Long reads, or waiting for the catalogue write lock
        // (held by the import and the info sources).
        ["v1", "catalogue", "search" | "sources" | "proposals" | "import" | "enrich"]
        | ["v1", "catalogue", "masques", ..]
        // Full rescan: progress is counted over the whole database.
        | ["v1", "catalogue", "rescan", ..]
        | ["v1", "doublons", ..] => Kind::Catalogue,
        ["v1", "catalogue", "bande-annonce", ..] => Kind::Trailer,
        ["v1", "catalogue", "recherche-distante", ..]
        | ["v1", "serveur" | "seedbox" | "destination" | "calendrier" | "lisible" | "tele" | "boutique", ..]
        | ["v1", "torrents", _, "lire", _]
        | ["v1", "torrents", "fichier" | "contenu"]
        | ["v1", "shares", "torrents" | "sous-dossiers" | "torrent-prive" | "analyse" | "associer"]
        | ["v1", "maj", "verifier" | "source" | "installer" | "precedente"]
        | ["v1", "pseudo", "verifier"]
        | ["v1", "demandes", "recherche"]
        | ["v1", "sous-titres", ..]
        | ["v1", "rangement", "ranger-tout" | "serveur"]
        | ["v1", "outils", "torrent"]
        | ["v1", "scan"] => Kind::Waiting,
        ["v1", "ffmpeg" | "demandes"] if *method == Method::Post => Kind::Waiting,
        ["v1", "catalogue", "image", _] => Kind::Images,
        _ => Kind::Quick,
    }
}

/// Opens the API right away, before the rest of the service is ready: the
/// startup (torrent engine, shares) can take several minutes, and
/// an unanswered request would make the service look crashed. Meanwhile,
/// each request immediately receives a "service is starting" answer (503).
pub fn serve_early(server: Server, token: String) -> Starting {
    use std::sync::mpsc;
    let server = Arc::new(server);
    let ready: Arc<std::sync::OnceLock<Services>> = Default::default();
    let expected = Arc::new(format!("Bearer {token}"));
    let token = Arc::new(token);
    let mut workers = Vec::new();
    let mut queue = |count: usize| {
        let (tx, rx) = mpsc::channel::<Request>();
        let rx = Arc::new(Mutex::new(rx));
        let pending = Arc::new(AtomicUsize::new(0));
        for _ in 0..count {
            let (rx, ready, expected) = (rx.clone(), ready.clone(), expected.clone());
            let pending = pending.clone();
            workers.push(std::thread::spawn(move || loop {
                let next = rx.lock().map(|rx| rx.recv());
                let Ok(Ok(request)) = next else {
                    return;
                };
                pending.fetch_sub(1, Ordering::Relaxed);
                match ready.get() {
                    Some(services) => answer(request, &expected, services),
                    None => starting(request),
                }
            }));
        }
        Lane { tx, pending }
    };
    let quick = queue(QUICK_WORKERS);
    let catalogue = queue(CATALOGUE_WORKERS);
    let waiting = queue(WAITING_WORKERS);
    let images = queue(IMAGE_WORKERS);
    let trailer = queue(TRAILER_WORKERS);
    workers.extend((0..FRONT).map(|_| {
        let (server, ready, expected, token) = (
            server.clone(),
            ready.clone(),
            expected.clone(),
            token.clone(),
        );
        let (quick, catalogue, waiting, images, trailer) = (
            quick.clone(),
            catalogue.clone(),
            waiting.clone(),
            images.clone(),
            trailer.clone(),
        );
        std::thread::spawn(move || {
            while let Ok(request) = server.recv() {
                if from_elsewhere(&request) && !outside_allowed(&request, ready.get()) {
                    let _ = request.respond(Response::empty(403));
                    continue;
                }
                // Client challenge, even during startup: it checks that
                // it is indeed this service listening before sending the token.
                if request.url().starts_with(local_api::CHALLENGE_PATH) {
                    answer_challenge(request, &token);
                    continue;
                }
                match ready.get() {
                    None => starting(request),
                    Some(services) if request.url() == STATUS_PATH => {
                        answer(request, &expected, services)
                    }
                    Some(_) => {
                        let to = match kind(request.method(), request.url()) {
                            Kind::Quick => &quick,
                            Kind::Catalogue => &catalogue,
                            Kind::Waiting => &waiting,
                            Kind::Images => &images,
                            Kind::Trailer => &trailer,
                        };
                        if to.pending.load(Ordering::Relaxed) >= MAX_PENDING {
                            busy_now(request);
                            continue;
                        }
                        to.pending.fetch_add(1, Ordering::Relaxed);
                        if to.tx.send(request).is_err() {
                            return;
                        }
                    }
                }
            }
        })
    }));
    Starting { ready, workers }
}

/// Request queue: sending to its threads and number waiting.
#[derive(Clone)]
struct Lane {
    tx: std::sync::mpsc::Sender<Request>,
    pending: Arc<AtomicUsize>,
}

/// Full queue: "busy" right away, the interface will retry.
fn busy_now(request: Request) {
    let header = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let body = json!({ "error": "Le service est très occupé, réessaie dans un instant." });
    let _ = request.respond(
        Response::from_string(body.to_string())
            .with_status_code(503)
            .with_header(header),
    );
}

/// API open, services starting.
pub struct Starting {
    ready: std::sync::Arc<std::sync::OnceLock<Services>>,
    workers: Vec<std::thread::JoinHandle<()>>,
}

impl Starting {
    /// The service is ready: requests are processed for real.
    pub fn ready(self, services: Services) {
        let _ = self.ready.set(services);
        for worker in self.workers {
            let _ = worker.join();
        }
    }
}

fn answer_challenge(request: Request, token: &str) {
    let header = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let response = match challenge_reply(request.url(), token) {
        Some(body) => Response::from_string(body),
        None => Response::from_string(json!({ "error": "Défi invalide." }).to_string())
            .with_status_code(400),
    };
    let _ = request.respond(response.with_header(header));
}

/// JSON answer to the challenge of address `url` (`/v1/defi?n=…`).
fn challenge_reply(url: &str, token: &str) -> Option<String> {
    let nonce = url
        .strip_prefix(local_api::CHALLENGE_PATH)?
        .strip_prefix("?n=")
        .filter(|n| local_api::is_nonce(n))?;
    serde_json::to_string(&local_api::ChallengeReply {
        proof: local_api::challenge_answer(token, nonce),
    })
    .ok()
}

fn starting(request: Request) {
    let header = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let body = json!({ "error": veldra_core::local_api::STARTING }).to_string();
    let _ = request.respond(
        Response::from_string(body)
            .with_status_code(503)
            .with_header(header),
    );
}

fn answer(mut request: Request, expected: &str, services: &Services) {
    // Torznab: no application token, but its own key (`apikey`).
    if crate::torznab::Torznab::handles(request.url()) {
        services.torznab.answer(request);
        return;
    }
    let authorized = request
        .headers()
        .iter()
        .any(|h| h.field.equiv("Authorization") && constant_time_eq(h.value.as_str(), expected));
    // Reading a downloaded file: raw bytes, in chunks.
    if authorized {
        if let Some(response) = crate::torrent::files::answer_raw(&services.engine, &request) {
            let _ = request.respond(response);
            return;
        }
    }
    let raw = authorized
        .then(|| crate::shop::api::raw(&services.shop, request.method(), request.url()))
        .flatten();
    let reply = match raw {
        Some(Ok((mime, bytes))) => {
            let _ = request.respond(raw_response(&mime, bytes));
            return;
        }
        Some(Err(e)) => Err(e),
        None if authorized => route(&mut request, services),
        None => Err((401, "Jeton invalide.".into())),
    };
    let (code, body) = match reply {
        Ok(value) => (200, value),
        Err((code, message)) => (code, json!({ "error": message })),
    };
    let json_header =
        Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let response = Response::from_string(body.to_string())
        .with_status_code(code)
        .with_header(json_header);
    // A lost answer (client gone) is not a service error.
    let _ = request.respond(response);
}

/// Raw bytes (file of a Shop wallpaper), never interpreted.
fn raw_response(mime: &str, bytes: Vec<u8>) -> Response<std::io::Cursor<Vec<u8>>> {
    let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("valid header");
    let mime = if mime.is_empty() {
        "application/octet-stream"
    } else {
        mime
    };
    Response::from_data(bytes)
        .with_header(header("Content-Type", mime))
        .with_header(header("X-Content-Type-Options", "nosniff"))
}

fn route(request: &mut Request, s: &Services) -> Reply {
    let method = request.method().clone();
    let url = request.url().to_owned();
    let parts: Vec<&str> = url.trim_start_matches('/').split('/').collect();

    if let Some(rest) = url.strip_prefix("/v1/messagerie/") {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path: Vec<&str> = path.split('/').collect();
        return crate::messaging::local::route(&s.messaging, request, &path, query);
    }

    if let Some(rest) = url
        .strip_prefix("/v1/boutique")
        .filter(|r| r.is_empty() || r.starts_with(['/', '?']))
    {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        return crate::shop::api::route(&s.shop, request, &path, query);
    }

    if let Some(rest) = url
        .strip_prefix("/v1/seedbox")
        .filter(|r| r.is_empty() || r.starts_with('/'))
    {
        let path: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
        return crate::seedbox::api::route(s, request, &path);
    }

    if let Some(rest) = url
        .strip_prefix("/v1/destination")
        .filter(|r| r.is_empty() || r.starts_with('/'))
    {
        let path: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
        return crate::destination::route(&s.rt, request, &path);
    }

    if let Some(reply) = crate::compat::route(&s.engine, &s.rt, request) {
        return reply;
    }
    if let Some(reply) = crate::cast::route(&s.engine, request) {
        return reply;
    }
    if let Some(rest) = url
        .strip_prefix("/v1/serveur")
        .filter(|r| r.is_empty() || r.starts_with('/'))
    {
        let path: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
        let cx = crate::server::api::Context {
            rt: &s.rt,
            updater: &s.updater,
            peers: &s.peers,
        };
        return crate::server::api::route(&cx, request, &path);
    }

    if let Some(reply) = crate::home::api::route(&s.home, request) {
        return reply;
    }
    if let Some(reply) = crate::rescan::route(s, request) {
        return reply;
    }
    if let Some(reply) = crate::reviews::route(s, request, &parts) {
        return reply;
    }

    if let Some(rest) = url.strip_prefix("/v1/calendrier") {
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
        return crate::calendar::local::route(&s.calendar, &s.rt, request, &path, query);
    }

    match (method, parts.as_slice()) {
        (Method::Get, _) if url == STATUS_PATH => status(s),
        (Method::Get, ["v1", "torznab"]) => Ok(s.torznab.state()),
        (Method::Post, ["v1", "torznab", "cle"]) => s.torznab.renew_key().map_err(|e| (500, e)),
        (Method::Put, ["v1", "torznab"]) => {
            #[derive(Deserialize)]
            struct Ask {
                lan: bool,
            }
            let ask: Ask = body(request)?;
            s.torznab.set_lan(ask.lan).map_err(|e| (500, e))
        }
        (Method::Get, ["v1", "veille"]) => Ok(serde_json::json!(crate::disk_sleep::state())),
        (Method::Post, ["v1", "veille", "seance"]) => {
            if crate::disk_sleep::run_now() {
                Ok(serde_json::json!({ "done": true }))
            } else {
                Err((409, "La veille des disques n'est pas activée.".into()))
            }
        }
        (Method::Get, ["v1", "maillage", "relais"]) => Ok(serde_json::json!({
            "relais": crate::seen_relays::list(crate::import::text::now()),
        })),
        (Method::Post, ["v1", "catalogue", "search"]) => {
            let mut q: SearchQuery = body(request)?;
            {
                let settings = s.settings.read().map_err(internal)?;
                q.hide_adult = settings.hide_adult;
                q.hide_publishers =
                    crate::catalogue::reputation::hide_threshold(&settings.hide_publishers);
            }
            let found = s.readers.heavy().search(&q).map_err(busy)?;
            to_json(found)
        }
        // Progress of a search under way ("Load more"): fast queue.
        (Method::Get, ["v1", "catalogue", "etape", id]) => {
            if !crate::catalogue::steps::valid(id) {
                return Err((400, "Numéro de suivi invalide.".into()));
            }
            let mut reply = match crate::catalogue::steps::lire(id) {
                Some(a) => to_json(a)?,
                None => serde_json::json!({ "etape": null }),
            };
            // Cleanup in progress: often the cause of a slow search.
            if let Some((done, total)) = crate::catalogue::steps::menage() {
                reply["menage"] = serde_json::json!({ "fait": done, "total": total });
            }
            Ok(reply)
        }
        // Few results here: the query goes to the other Veldra instances.
        (Method::Post, ["v1", "catalogue", "recherche-distante"]) => {
            #[derive(serde::Deserialize)]
            struct Ask {
                query: String,
                #[serde(default)]
                category: Option<String>,
            }
            let ask: Ask = body(request)?;
            let category = ask
                .category
                .as_deref()
                .and_then(veldra_core::listing::Category::parse);
            let outcome =
                crate::peer_search::ask(&s.peers, &s.catalogue, &s.settings, &ask.query, category);
            to_json(outcome)
        }
        (Method::Get, ["v1", "catalogue", "fiche", id]) => {
            // Listing redone since the list was displayed: its new version.
            let id = &s.readers.get().current_id(id).map_err(internal)?;
            hidden_adult(s, id)?;
            let detail = s.readers.get().get(id).map_err(internal)?;
            // Opening date: only if writing is free.
            if let Ok(cat) = s.catalogue.try_lock() {
                cat.mark_opened(id);
            }
            match detail {
                Some(detail) => to_json(detail),
                None => Err((404, "Fiche introuvable.".into())),
            }
        }
        // "Check" on the listing: immediately re-polls its torrents on the
        // DHT. Still no source: the listing leaves the catalogue (see
        // `catalogue::health`).
        // With `"auto": true` (listing opened with no poll at all), it is an
        // ordinary poll: an empty result does not remove it right away.
        (Method::Post, ["v1", "catalogue", "fiche", id, "sante"]) => {
            #[derive(serde::Deserialize, Default)]
            struct Recheck {
                #[serde(default)]
                auto: bool,
            }
            let auto = body_up_to::<Recheck>(request, 1024)
                .unwrap_or_default()
                .auto;
            let id = &s.readers.get().current_id(id).map_err(internal)?;
            hidden_adult(s, id)?;
            if !s.readers.get().health_checkable(id).map_err(internal)? {
                return Err((
                    403,
                    "Cette fiche n'est pas vérifiée sur le réseau (fiche privée ou à vous).".into(),
                ));
            }
            let hashes = s.readers.get().listing_torrents(id).map_err(internal)?;
            if hashes.is_empty() {
                return Err((404, "Cette fiche n'a pas de torrent à vérifier.".into()));
            }
            let dht = s.importer.dht();
            if dht.get().is_none() {
                return Err((
                    503,
                    "Le réseau DHT n'est pas encore prêt, réessaie dans un instant.".into(),
                ));
            }
            let found = s.rt.block_on(async {
                let mut tasks = tokio::task::JoinSet::new();
                for hash in hashes.into_iter().take(4) {
                    let dht = dht.clone();
                    tasks.spawn(async move {
                        let peers = crate::import::folder::peers(&dht, &hash).await;
                        (hash, peers.ok())
                    });
                }
                let mut found = Vec::new();
                while let Some(Ok((hash, Some(peers)))) = tasks.join_next().await {
                    found.push((hash, peers.min(u32::MAX as usize) as u32));
                }
                found
            });
            if found.is_empty() {
                return Err((503, "Vérification impossible pour le moment.".into()));
            }
            {
                let cat = s.catalogue.lock().map_err(|_| internal("catalogue"))?;
                let now = crate::import::text::now();
                for (hash, peers) in &found {
                    if auto {
                        cat.record_check(hash, *peers, now).map_err(internal)?;
                    } else {
                        cat.record_manual_check(hash, *peers, now)
                            .map_err(internal)?;
                    }
                }
            }
            let reader = s.readers.get();
            Ok(json!({
                "health": reader.health_of(id),
                "hidden": reader.is_hidden(id).map_err(internal)?,
            }))
        }
        // Same file published several times: all its copies.
        (Method::Get, ["v1", "catalogue", "fiche", id, "copies"]) => {
            let id = &s.readers.get().current_id(id).map_err(internal)?;
            hidden_adult(s, id)?;
            to_json(s.readers.get().copies_of(id).map_err(internal)?)
        }
        // Discussion room of the listing (see `messaging::fiches`).
        (method @ (Method::Get | Method::Post), ["v1", "catalogue", "fiche", id, "salon"]) => {
            let id = &s.readers.get().current_id(id).map_err(internal)?;
            hidden_adult(s, id)?;
            let Some(room) = s.readers.get().discussion_room(id).map_err(internal)? else {
                return Err((404, "Fiche introuvable.".into()));
            };
            if method == Method::Post {
                #[derive(serde::Deserialize)]
                struct Post {
                    message: veldra_core::messaging::ChatMessage,
                }
                let post: Post = body_up_to(request, 16 * 1024)?;
                if post.message.room != room {
                    return Err((400, "Message invalide.".into()));
                }
                s.messaging
                    .post_listing(post.message)
                    .map_err(|e| (400, e.to_owned()))?;
            }
            let messages = s.messaging.listing_messages(&room);
            Ok(json!({ "room": room, "messages": messages }))
        }
        (Method::Get, ["v1", "catalogue", "torrent", hash]) => {
            check_hash(hash)?;
            let found = s.readers.get().by_hash(hash).map_err(internal)?;
            match found {
                Some(id) => Ok(serde_json::json!({ "id": id })),
                None => Err((404, "Aucune fiche pour ce téléchargement.".into())),
            }
        }
        (Method::Get, ["v1", "catalogue", "bande-annonce", rest]) => {
            let (id, lang) = rest.split_once("?langue=").unwrap_or((rest, "fr"));
            let lang = if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) {
                lang
            } else {
                "fr"
            };
            let listing = {
                let cat = s.readers.get();
                cat.get(&cat.current_id(id).map_err(internal)?)
                    .map_err(internal)?
            };
            let Some(detail) = listing else {
                return Err((404, "Fiche introuvable.".into()));
            };
            let url =
                s.rt.block_on(crate::trailer::url(&detail.listing.body, lang));
            Ok(json!({ "url": url }))
        }
        (Method::Get, ["v1", "catalogue", "image", id]) => {
            let id = &s.readers.get().current_id(id).map_err(internal)?;
            if hidden_adult(s, id).is_err() {
                return Ok(json!({ "image_hex": null }));
            }
            let image = s.readers.images().image(id).map_err(internal)?;
            Ok(json!({ "image_hex": image }))
        }
        (Method::Get, ["v1", "catalogue", "sources"]) => {
            let counts = s.readers.heavy().origin_counts().map_err(busy)?;
            // Total before sorting by source: each listing once.
            let total: u64 = counts.iter().map(|(_, n)| u64::from(*n)).sum();
            let mut counts: serde_json::Map<String, serde_json::Value> =
                counts.into_iter().map(|(k, v)| (k, json!(v))).collect();
            // The listings of a folder are filed with the shares (origin
            // "me"): we give them back to their source for the counter.
            let sources = s.settings.read().map_err(internal)?.sources.clone();
            // Count specific to each folder since its last full read.
            let status = s.importer.status();
            for c in sources.custom.iter().filter(|c| c.kind == "dossier") {
                // Not counted yet: null ("count in progress"), never the
                // total of all folders.
                counts.insert(c.id.clone(), json!(status.folder_counts.get(&c.id)));
            }
            let used = catalogue_bytes();
            // Listings hidden because their torrent is dead (see `sante`).
            let hidden_dead = s.readers.heavy().hidden_count().unwrap_or(0);
            Ok(
                json!({ "import": s.importer.status(), "counts": counts, "total": total, "used_bytes": used, "max_mb": cache_ceiling(used), "hidden_dead": hidden_dead }),
            )
        }
        (Method::Post, ["v1", "catalogue", "import"]) => {
            #[derive(Default, Deserialize)]
            struct Ask {
                /// A single source ("src3"): Refresh button of a folder.
                source: Option<String>,
            }
            let ask: Ask = body(request).unwrap_or_default();
            let mut sources = s.settings.read().map_err(internal)?.active_sources();
            if let Some(id) = ask.source {
                sources.custom.retain(|c| c.id == id && c.enabled);
                if sources.custom.is_empty() {
                    return Err((404, "Source inconnue ou coupée.".into()));
                }
                sources.archive_org = false;
            }
            s.importer.start(&sources);
            Ok(json!({ "import": s.importer.status() }))
        }
        (Method::Get, ["v1", "catalogue", "masques"]) => {
            let list = s.readers.heavy().masked_publishers().map_err(busy)?;
            to_json(list)
        }
        (Method::Post, ["v1", "catalogue", "masques"]) => {
            #[derive(Deserialize)]
            struct Ask {
                publisher: String,
                #[serde(default)]
                name: String,
            }
            let ask: Ask = body(request)?;
            let removed = s
                .catalogue
                .lock()
                .map_err(internal)?
                .mask_publisher(&ask.publisher, &ask.name, crate::import::text::now())
                .map_err(|e| (400, e))?;
            Ok(json!({ "removed": removed }))
        }
        (Method::Delete, ["v1", "catalogue", "masques", key]) => {
            let found = s
                .catalogue
                .lock()
                .map_err(internal)?
                .unmask_publisher(key)
                .map_err(internal)?;
            Ok(json!({ "found": found }))
        }
        (Method::Get, ["v1", "catalogue", "proposals"]) => {
            let settings = s.settings.read().map_err(internal)?;
            let per_category = s.readers.heavy().category_counts().map_err(busy)?;
            let mut list = s.proposals.suggestions(&settings);
            list.extend(crate::import::suggest::collections(
                &settings,
                &per_category,
            ));
            to_json(list)
        }
        (Method::Post, ["v1", "catalogue", "enrich"]) => {
            #[derive(Default, Deserialize)]
            struct Ask {
                source: Option<String>,
            }
            let ask: Ask = body(request).unwrap_or_default();
            relaunch(s, ask.source.as_deref())?;
            Ok(json!({}))
        }
        (Method::Get, ["v1", "shares"]) => to_json(s.shares.list()),
        (Method::Post, ["v1", "shares", "torrents"]) => {
            #[derive(serde::Deserialize)]
            struct Ask {
                path: std::path::PathBuf,
            }
            let ask: Ask = body(request)?;
            to_json(crate::torrent::existing::guess(&ask.path))
        }
        // Subfolders of a folder: the interface then offers one torrent
        // per subfolder.
        (Method::Post, ["v1", "shares", "sous-dossiers"]) => {
            #[derive(serde::Deserialize)]
            struct Ask {
                path: std::path::PathBuf,
            }
            let ask: Ask = body(request)?;
            let folders = crate::shares::library_items(&ask.path)
                .unwrap_or_default()
                .iter()
                .filter(|p| p.is_dir())
                .count();
            Ok(json!({ "folders": folders }))
        }
        // Add a share: the folder's items, their type and the
        // .torrent files it already contains.
        (Method::Post, ["v1", "shares", "analyse"]) => {
            #[derive(serde::Deserialize)]
            struct Ask {
                path: std::path::PathBuf,
                /// First request: a finished analysis is redone.
                #[serde(default)]
                fresh: bool,
            }
            let ask: Ask = body(request)?;
            let analysis = crate::pick::analyse_live(&ask.path, ask.fresh)
                .ok_or((400, "Ce dossier est illisible.".to_string()))?;
            to_json(analysis)
        }
        // The item of each added .torrent (or the one chosen by hand).
        (Method::Post, ["v1", "shares", "associer"]) => {
            #[derive(serde::Deserialize)]
            struct Torrent {
                file: std::path::PathBuf,
                #[serde(default)]
                item: Option<String>,
            }
            #[derive(serde::Deserialize)]
            struct Ask {
                path: std::path::PathBuf,
                torrents: Vec<Torrent>,
            }
            let ask: Ask = body(request)?;
            let items = crate::pick::known_items(&ask.path)
                .ok_or((400, "Ce dossier est illisible.".to_string()))?;
            let torrents: Vec<_> = ask
                .torrents
                .into_iter()
                .take(500)
                .map(|t| (t.file, t.item))
                .collect();
            to_json(crate::pick::associate(&ask.path, &items, &torrents))
        }
        // A .torrent chosen by hand: the interface refuses a private torrent.
        (Method::Post, ["v1", "shares", "torrent-prive"]) => {
            #[derive(serde::Deserialize)]
            struct Ask {
                path: std::path::PathBuf,
            }
            let ask: Ask = body(request)?;
            Ok(json!({ "private": crate::torrent::existing::file_is_private(&ask.path) }))
        }
        (Method::Post, ["v1", "restart"]) => {
            // The automatic startup (systemd) or the client restarts the
            // service, which then re-reads its ports.
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::process::exit(75);
            });
            Ok(json!({}))
        }
        // Intended stop (`veldrad stop`), once systemd has been notified.
        (Method::Post, ["v1", "arret"]) => {
            std::thread::spawn(|| {
                std::thread::sleep(std::time::Duration::from_millis(300));
                std::process::exit(0);
            });
            Ok(json!({}))
        }
        (Method::Get, ["v1", "scan"]) => {
            // Long read: never on the listing connections.
            let stats = SCAN_STATS
                .get(|| s.readers.heavy().scan_stats())
                .map_err(busy)?;
            Ok(json!({
                "scanners": crate::scan::snapshot(),
                "categories": stats,
                "import": s.importer.status(),
                "sync": {
                    "next": crate::peers::next_pull(),
                    "peers": s.peers.read().map(|p| p.len()).unwrap_or(0),
                },
            }))
        }
        (Method::Post, ["v1", "pseudo", "verifier"]) => {
            #[derive(Deserialize)]
            struct Ask {
                n: String,
            }
            let ask: Ask = body(request)?;
            Ok(json!({ "owner": s.pseudos.owner(&ask.n) }))
        }
        (Method::Post, ["v1", "pseudo"]) => {
            let claim: veldra_core::Claim = body(request)?;
            s.pseudos.reserve(claim).map_err(|e| (409, e))?;
            Ok(json!({}))
        }
        (Method::Post, ["v1", "createur"]) => {
            let letter: veldra_core::creator_mail::Letter = body_up_to(request, 4 * 1024 * 1024)?;
            if !s.creator_mail.add(&letter, crate::creator_mail::HERE) {
                return Err((400, "Lettre refusée.".into()));
            }
            Ok(serde_json::json!({}))
        }
        (Method::Get, ["v1", "createur", "lettres"]) => to_json(s.creator_mail.all()),
        (Method::Get, ["v1", "vpn"]) => {
            let network = s
                .settings
                .read()
                .map(|st| st.network.clone())
                .unwrap_or_default();
            to_json(crate::vpn::report(&network))
        }
        (Method::Post, ["v1", "vpn", "wireguard"]) => {
            #[derive(Deserialize)]
            struct Import {
                path: String,
            }
            let import: Import = body(request)?;
            let tunnel = crate::vpn::wireguard::import(std::path::Path::new(&import.path))
                .map_err(|e| (400, e))?;
            to_json(tunnel)
        }
        (Method::Delete, ["v1", "vpn", "wireguard", name]) => {
            crate::vpn::wireguard::remove(name).map_err(|e| (400, e))?;
            Ok(serde_json::json!({}))
        }
        (Method::Get, ["v1", "maj"]) => to_json(s.updater.status()),
        (Method::Post, ["v1", "maj", "verifier"]) => {
            crate::update::check_now(&s.rt, s.updater.clone(), s.peers.clone());
            to_json(s.updater.status())
        }
        (Method::Put, ["v1", "maj", "source"]) => {
            #[derive(Deserialize)]
            struct Chosen {
                #[serde(default)]
                source: Option<String>,
                #[serde(default)]
                auto: Option<bool>,
            }
            let chosen: Chosen = body(request)?;
            let source = match chosen.source.as_deref() {
                None => None,
                Some(text) => Some(
                    crate::update::source::Source::parse(text)
                        .ok_or((400, "source inconnue".to_string()))?,
                ),
            };
            s.updater
                .set_choice(source, chosen.auto)
                .map_err(internal)?;
            // New source: we query it right away.
            if source.is_some_and(|x| x != crate::update::source::Source::Aucune) {
                crate::update::check_now(&s.rt, s.updater.clone(), s.peers.clone());
            }
            to_json(s.updater.status())
        }
        (Method::Post, ["v1", "maj", "installer"]) => {
            s.updater.install_ready().map_err(|e| (409, e))?;
            to_json(s.updater.status())
        }
        (Method::Post, ["v1", "maj", "precedente"]) => {
            s.updater.rollback().map_err(|e| (409, e))?;
            to_json(s.updater.status())
        }
        (Method::Put, ["v1", "maj", "createur"]) => {
            #[derive(Deserialize)]
            struct Key {
                #[serde(rename = "cle")]
                key: String,
            }
            let key: Key = body(request)?;
            s.updater.set_creator(&key.key).map_err(|e| (400, e))?;
            to_json(s.updater.status())
        }
        (Method::Delete, ["v1", "maj", "createur"]) => {
            s.updater.forget_creator().map_err(internal)?;
            to_json(s.updater.status())
        }
        (Method::Post, ["v1", "maj", "contresigner"]) => {
            s.updater.countersign().map_err(|e| (409, e))?;
            to_json(s.updater.status())
        }
        (Method::Get, ["v1", "settings"]) => to_json(s.settings.read().map_err(internal)?.clone()),
        (Method::Put, ["v1", "settings"]) => {
            let mut new = body::<Settings>(request)?.sanitized();
            let current = s.settings.read().map_err(internal)?.cache_limit_mb;
            // The current value may be kept, but not exceed what the disk allows.
            let ceiling = cache_ceiling(catalogue_bytes()).max(current);
            new.cache_limit_mb = new.cache_limit_mb.min(ceiling);
            update_settings(s, |set| *set = new)
        }
        (Method::Get, ["v1", "outils", "torrent"]) => to_json(s.maker.status()),
        (Method::Post, ["v1", "outils", "torrent"]) => {
            #[derive(Deserialize)]
            struct Make {
                path: std::path::PathBuf,
                #[serde(default)]
                trackers: Vec<String>,
            }
            let make: Make = body(request)?;
            let out = s
                .settings
                .read()
                .map_err(internal)?
                .download_dir
                .join("Torrents créés");
            s.maker
                .start(&s.rt, make.path, make.trackers, out)
                .map_err(|e| (400, e))?;
            to_json(s.maker.status())
        }
        (Method::Get, ["v1", "torrents"]) => to_json(s.engine.list()),
        (Method::Get, ["v1", "torrents", "etat"]) => {
            let settings = s.settings.read().map_err(internal)?.clone();
            to_json(s.engine.health(&settings))
        }
        (Method::Get, ["v1", "torrents", id, "fichiers"]) => {
            to_json(s.engine.files(id).map_err(bad)?)
        }
        (Method::Get, ["v1", "torrents", id, "sante"]) => {
            to_json(s.engine.detail(id).map_err(bad)?)
        }
        (Method::Post, ["v1", "torrents"]) => {
            #[derive(Deserialize)]
            struct Add {
                magnet: String,
            }
            let add: Add = body(request)?;
            let settings = s.settings.read().map_err(internal)?.clone();
            let id = s
                .engine
                .add_magnet(add.magnet.trim(), &settings)
                .map_err(bad)?;
            Ok(json!({ "id": id }))
        }
        // "Generate a .torrent": to ask again as long as the answer is "recherche".
        (Method::Post, ["v1", "torrents", "fichier"]) => {
            #[derive(Deserialize)]
            struct Export {
                magnet: String,
            }
            let export: Export = body(request)?;
            to_json(s.engine.export_torrent(export.magnet.trim()))
        }
        // "See files" of a listing: executables spotted before any
        // download. To ask again as long as the answer is "recherche".
        (Method::Post, ["v1", "torrents", "contenu"]) => {
            #[derive(Deserialize)]
            struct Contents {
                magnet: String,
            }
            let asked: Contents = body(request)?;
            to_json(s.engine.torrent_contents(asked.magnet.trim()))
        }
        // Trackers added by hand (#62): downloads and shares.
        (Method::Get, ["v1", "torrents", id, "trackers"]) => {
            check_hash(id)?;
            to_json(s.engine.trackers(id).map_err(bad)?)
        }
        (Method::Post, ["v1", "torrents", id, "trackers"]) => {
            check_hash(id)?;
            #[derive(Deserialize)]
            struct Add {
                urls: String,
            }
            let add: Add = body(request)?;
            to_json(s.engine.add_trackers(id, &add.urls).map_err(bad)?)
        }
        (Method::Post, ["v1", "torrents", id, "trackers", "retirer"]) => {
            check_hash(id)?;
            #[derive(Deserialize)]
            struct Remove {
                url: String,
            }
            let remove: Remove = body(request)?;
            to_json(s.engine.remove_tracker(id, &remove.url).map_err(bad)?)
        }
        (Method::Post, ["v1", "torrents", id, "trackers", "verifier"]) => {
            check_hash(id)?;
            to_json(s.engine.check_trackers(id).map_err(bad)?)
        }
        // Sharing duration of a download: `{"days": 7}`,
        // `{"until": …}` or `{}` for endless.
        (Method::Post, ["v1", "torrents", id, "duree"]) => {
            check_hash(id)?;
            #[derive(Deserialize)]
            struct Seed {
                days: Option<u32>,
                until: Option<i64>,
            }
            let seed: Seed = body(request)?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs() as i64);
            let limit = crate::torrent::duration::parse(seed.days, seed.until, now)
                .map_err(|e| (400, e))?;
            s.engine.set_seed_time(id, limit).map_err(bad)?;
            Ok(json!({}))
        }
        // OpenSubtitles subtitles (user's key): search by
        // title and language, then download of a chosen file.
        (Method::Post, ["v1", "sous-titres", "recherche"]) => {
            #[derive(Deserialize)]
            struct Search {
                query: String,
                lang: String,
            }
            let q: Search = body(request)?;
            to_json(
                s.rt.block_on(crate::subtitles::search(&q.query, &q.lang))
                    .map_err(bad)?,
            )
        }
        (Method::Post, ["v1", "sous-titres", "telecharger"]) => {
            #[derive(Deserialize)]
            struct Download {
                file_id: u64,
            }
            let d: Download = body(request)?;
            to_json(
                s.rt.block_on(crate::subtitles::download(d.file_id))
                    .map_err(bad)?,
            )
        }
        (Method::Post, ["v1", "torrents", id, action]) => {
            match *action {
                "pause" => s.engine.pause(id),
                "reprendre" => s.engine.resume(id),
                "supprimer" => s.engine.remove(id, false),
                "supprimer-fichiers" => s.engine.remove(id, true),
                _ => return Err((404, "Action inconnue.".into())),
            }
            .map_err(bad)?;
            Ok(json!({}))
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

/// Space taken on disk by the catalogue (SQLite database and journal).
fn catalogue_bytes() -> u64 {
    let dir = veldra_core::paths::data_dir();
    [
        "catalogue.sqlite3",
        "catalogue.sqlite3-wal",
        "catalogue.sqlite3-shm",
    ]
    .iter()
    .filter_map(|f| std::fs::metadata(dir.join(f)).ok())
    .map(|m| m.len())
    .sum()
}

/// Cap of the space reserved for listings according to the data disk.
fn cache_ceiling(used: u64) -> u32 {
    let dir = veldra_core::paths::data_dir();
    let free = crate::torrent::disk::available(&dir).unwrap_or(0);
    let total = crate::torrent::disk::total(&dir).unwrap_or(0);
    veldra_core::settings::cache_ceiling_mb(free, total, used)
}

fn status(s: &Services) -> Reply {
    let mut status = s.status.read().map_err(internal)?.clone();
    let (down, up) = s.engine.totals();
    status.download_bps = down;
    status.upload_bps = up;
    status.online = s.messaging.online_others();
    status.memory_bytes = crate::resources::memory_bytes().unwrap_or(0);
    to_json(status)
}

/// Refuses an X-content listing while it is hidden (link from a
/// notification, from another Veldra, from a download…).
pub(crate) fn hidden_adult(s: &Services, id: &str) -> Result<(), (u16, String)> {
    let hide = s.settings.read().map_err(internal)?.hide_adult;
    if hide && s.readers.get().is_adult(id).map_err(internal)? {
        return Err((404, "Fiche masquée : le contenu X est masqué.".into()));
    }
    Ok(())
}

fn update_settings(s: &Services, change: impl FnOnce(&mut Settings)) -> Reply {
    let (old, new) = {
        let mut settings = s.settings.write().map_err(internal)?;
        let old = settings.clone();
        change(&mut settings);
        settings
            .save()
            .map_err(|_| (500, "Impossible d'enregistrer les réglages.".to_owned()))?;
        (old, settings.clone())
    };
    s.engine.apply(&new);
    if new.cache_limit_mb < old.cache_limit_mb {
        let _ = s
            .catalogue
            .lock()
            .map_err(internal)?
            .trim_peer_cache(u64::from(new.cache_limit_mb) * 1024 * 1024);
    }
    s.importer
        .sync(&old.active_sources(), &new.active_sources());
    if old.sources.peers && !new.sources.peers {
        let _ = s
            .catalogue
            .lock()
            .map_err(internal)?
            .remove_origin(crate::peers::ORIGIN);
    }
    if old.shares != new.shares {
        s.shares.sync(&new.shares);
    }
    to_json(new)
}

/// Restarts an info source right away (all of them without `source`). The
/// listings it had not found are searched again.
fn relaunch(s: &Services, source: Option<&str>) -> Result<(), (u16, String)> {
    let (categories, prefix): (&[&str], &str) = match source {
        None => {
            s.wake_enrich.notify_one();
            s.wake_meta.notify_one();
            return Ok(());
        }
        Some("tmdb") => (&["film", "serie"], ""),
        Some("tvmaze") => (&["film", "serie"], crate::catalogue::META_TRIED_PREFIX),
        Some("musicbrainz") => (&["musique"], crate::catalogue::META_TRIED_PREFIX),
        Some("openlibrary") => (&["livre"], crate::catalogue::META_TRIED_PREFIX),
        Some("igdb") => (&["jeu"], crate::catalogue::META_TRIED_PREFIX),
        Some("wikidata") => (
            &["logiciel", "document"],
            crate::catalogue::META_TRIED_PREFIX,
        ),
        Some(_) => return Err((400, "Source inconnue.".to_owned())),
    };
    s.catalogue
        .lock()
        .map_err(internal)?
        .forget_tried(categories, prefix)
        .map_err(internal)?;
    if prefix.is_empty() {
        s.wake_enrich.notify_one();
    } else {
        s.wake_meta.notify_one();
    }
    Ok(())
}

pub(crate) fn body<T: DeserializeOwned>(request: &mut Request) -> Result<T, (u16, String)> {
    body_up_to(request, MAX_BODY)
}

/// Like `body`, with another maximum size (messages with attachment).
pub(crate) fn body_up_to<T: DeserializeOwned>(
    request: &mut Request,
    max: u64,
) -> Result<T, (u16, String)> {
    let mut raw = Vec::new();
    request
        .as_reader()
        .take(max)
        .read_to_end(&mut raw)
        .map_err(|_| (400, "Requête illisible.".to_owned()))?;
    serde_json::from_slice(&raw).map_err(|_| (400, "Requête invalide.".to_owned()))
}

fn to_json<T: Serialize>(value: T) -> Reply {
    serde_json::to_value(value).map_err(internal)
}

/// Error of a long catalogue read: cut off for lack of time, it
/// tells the interface to retry rather than "internal error".
pub(crate) fn busy(e: rusqlite::Error) -> (u16, String) {
    if crate::catalogue::is_interrupted(&e) {
        (
            503,
            "Le catalogue est très occupé, réessaie dans un instant.".into(),
        )
    } else {
        internal(e)
    }
}

pub(crate) fn internal<E: std::fmt::Display>(e: E) -> (u16, String) {
    eprintln!("internal error: {e}");
    (500, "Erreur interne du service.".into())
}

fn bad(e: anyhow::Error) -> (u16, String) {
    (400, e.to_string())
}

/// Comparison without timing leak, so as not to let the token be guessed.
fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Torrent fingerprint: 40 hexadecimal characters.
fn check_hash(hash: &str) -> Result<(), (u16, String)> {
    if hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(())
    } else {
        Err((400, "Empreinte invalide.".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_requests_have_their_own_queue() {
        let get = |u| kind(&Method::Get, u);
        assert_eq!(get("/v1/catalogue/fiche/abc"), Kind::Quick);
        assert_eq!(get("/v1/catalogue/image/abc"), Kind::Images);
        assert_eq!(get("/v1/messagerie/salon/fr"), Kind::Quick);
        assert_eq!(get("/v1/settings"), Kind::Quick);
        assert_eq!(get("/v1/torrents"), Kind::Quick);
        assert_eq!(kind(&Method::Post, "/v1/catalogue/search"), Kind::Catalogue);
        assert_eq!(kind(&Method::Get, "/v1/catalogue/etape/a1"), Kind::Quick);
        assert_eq!(get("/v1/catalogue/sources"), Kind::Catalogue);
        assert_eq!(get("/v1/catalogue/rescan"), Kind::Catalogue);
        assert_eq!(
            kind(&Method::Delete, "/v1/catalogue/masques/k"),
            Kind::Catalogue
        );
        assert_eq!(kind(&Method::Post, "/v1/serveur/connecter"), Kind::Waiting);
        assert_eq!(
            get("/v1/catalogue/bande-annonce/x?langue=fr"),
            Kind::Trailer
        );
        assert_eq!(get("/v1/torrents/abc/lire/0?debut=0"), Kind::Waiting);
        assert_eq!(get("/v1/demandes/recherche?q=x"), Kind::Waiting);
    }

    #[test]
    fn service_picks_up_challenge_without_giving_its_token() {
        let nonce = "0123456789abcdef0123456789abcdef";
        let body = challenge_reply(&format!("/v1/defi?n={nonce}"), "jeton").unwrap();
        let reply: local_api::ChallengeReply = serde_json::from_str(&body).unwrap();
        assert_eq!(reply.proof, local_api::challenge_answer("jeton", nonce));
        assert!(!body.contains("jeton"));
        assert!(challenge_reply("/v1/defi?n=abc", "jeton").is_none());
        assert!(challenge_reply("/v1/defi", "jeton").is_none());
        assert!(challenge_reply(&format!("/v1/status?n={nonce}"), "jeton").is_none());
    }
}
