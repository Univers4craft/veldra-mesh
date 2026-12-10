//! Shared torrent health (see `catalogue::health`).
//!
//! Every `EVERY`, this PC probes a small slice of the catalogue's torrents
//! on the DHT (`BATCH`, the most useful first) and fetches the probes
//! of the other Veldra nodes. Each one probes a small part of the catalogue and
//! everyone benefits: a torrent seen alive by a peer does not need to
//! be probed here. The probes served to others are only those of this
//! PC (never those received), at most `PAGE` per request.

use std::collections::HashMap;
use std::net::SocketAddrV4;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use tiny_http::{Header, Request, Response};
use veldra_core::settings::Settings;

use crate::catalogue::health::Observation;
use crate::catalogue::Catalogue;
use crate::import::folder::{self, SharedDht};
use crate::peers::PeerList;

const EVERY: Duration = Duration::from_secs(10 * 60);
const FIRST_AFTER: Duration = Duration::from_secs(5 * 60);
/// Torrents probed by this PC on each round.
const BATCH: u32 = 60;
/// Simultaneous DHT probes.
const PARALLEL: usize = 4;
/// Probes served at most per request.
const PAGE: u32 = 5_000;
const MAX_PEERS: usize = 50;
const MAX_BYTES: usize = 2 * 1024 * 1024;

pub fn start(
    rt: &tokio::runtime::Handle,
    catalogue: Arc<Mutex<Catalogue>>,
    settings: Arc<RwLock<Settings>>,
    peers: PeerList,
    dht: mainline::Dht,
) {
    let shared = SharedDht::default();
    let _ = shared.set(dht);
    rt.spawn(run(catalogue, settings, peers, shared));
}

fn now() -> u64 {
    crate::import::text::now()
}

async fn run(
    catalogue: Arc<Mutex<Catalogue>>,
    settings: Arc<RwLock<Settings>>,
    peers: PeerList,
    dht: SharedDht,
) {
    let Ok(client) = crate::safe_http::peer_client(Duration::from_secs(20), Duration::from_secs(5))
    else {
        return;
    };
    let mut cursors: HashMap<SocketAddrV4, u64> = HashMap::new();
    crate::disk_sleep::pause(FIRST_AFTER).await;
    loop {
        if settings.read().map(|s| s.sources.peers).unwrap_or(false) {
            pull_all(&client, &catalogue, &peers, &mut cursors).await;
        }
        check_batch(&catalogue, &dht).await;
        let c = catalogue.clone();
        let _ = tokio::task::spawn_blocking(move || c.lock().map(|c| c.refresh_hidden(now())).ok())
            .await;
        crate::disk_sleep::pause(EVERY).await;
    }
}

/// Probes a slice of the catalogue's torrents on the DHT.
async fn check_batch(catalogue: &Arc<Mutex<Catalogue>>, dht: &SharedDht) {
    let c = catalogue.clone();
    let todo = tokio::task::spawn_blocking(move || {
        c.lock()
            .ok()
            .and_then(|c| c.health_todo(now(), BATCH).ok())
            .unwrap_or_default()
    })
    .await
    .unwrap_or_default();
    let limit = Arc::new(tokio::sync::Semaphore::new(PARALLEL));
    let mut tasks = tokio::task::JoinSet::new();
    for hash in todo {
        let (dht, limit, catalogue) = (dht.clone(), limit.clone(), catalogue.clone());
        tasks.spawn(async move {
            let _permit = limit.acquire().await;
            let Ok(peers) = folder::peers(&dht, &hash).await else {
                return;
            };
            let _ = tokio::task::spawn_blocking(move || {
                if let Ok(c) = catalogue.lock() {
                    let _ = c.record_check(&hash, peers.min(u32::MAX as usize) as u32, now());
                }
            })
            .await;
        });
    }
    while tasks.join_next().await.is_some() {}
}

/// Fetches the probes of the other Veldra nodes.
async fn pull_all(
    client: &reqwest::Client,
    catalogue: &Arc<Mutex<Catalogue>>,
    peers: &PeerList,
    cursors: &mut HashMap<SocketAddrV4, u64>,
) {
    let mut tasks = tokio::task::JoinSet::new();
    for peer in crate::peers::usable(peers).into_iter().take(MAX_PEERS) {
        let after = cursors.get(&peer).copied().unwrap_or(0);
        let client = client.clone();
        tasks.spawn(async move {
            let url = format!("http://{peer}/v1/sante?apres={after}");
            (peer, fetch(&client, &url).await.ok())
        });
    }
    while let Some(Ok((peer, list))) = tasks.join_next().await {
        let Some(list) = list else { continue };
        let now = now();
        // The cursor follows the peer's dates, never beyond now.
        if let Some(last) = list.iter().map(|o| o.t.min(now)).max() {
            cursors.insert(peer, last);
        }
        let c = catalogue.clone();
        let _ = tokio::task::spawn_blocking(move || {
            c.lock().map(|c| c.record_reports(&list, now)).ok()
        })
        .await;
    }
}

async fn fetch(client: &reqwest::Client, url: &str) -> anyhow::Result<Vec<Observation>> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_BYTES, "réponse trop lourde");
    }
    let mut list: Vec<Observation> = serde_json::from_slice(&raw)?;
    list.truncate(PAGE as usize);
    Ok(list)
}

/// Serves the probes of this PC (`/v1/sante?apres=<date>`); returns the request
/// if it does not concern them.
pub fn handle(request: Request, enabled: bool) -> Option<Request> {
    let Some(after) = request.url().strip_prefix("/v1/sante?apres=") else {
        return Some(request);
    };
    let json = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let list = after
        .parse::<u64>()
        .ok()
        .filter(|_| enabled)
        .and_then(|after| {
            let readers = crate::peer_search::readers()?;
            let cat = readers.heavy();
            cat.own_checks_since(after, PAGE).ok()
        });
    let response = match list {
        Some(list) => Response::from_string(serde_json::to_string(&list).unwrap_or_default()),
        None => Response::from_string("[]").with_status_code(404),
    };
    let _ = request.respond(response.with_header(json));
    None
}
