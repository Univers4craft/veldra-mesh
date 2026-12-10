//! Requests on the public listing server: each service serves its own
//! requests and those it has received (`GET /v1/demandes`), and collects those
//! of each peer along with their listings (see `peers`).

use std::net::SocketAddrV4;
use std::sync::{Arc, OnceLock};

use tiny_http::{Header, Request, Response};
use veldra_core::wish::Wish;

use super::Home;

const PATH: &str = "/v1/demandes";
/// Maximum size of a received list (posters included).
const MAX_BYTES: usize = 16 * 1024 * 1024;

static HOME: OnceLock<Arc<Home>> = OnceLock::new();

pub(super) fn set(home: Arc<Home>) {
    let _ = HOME.set(home);
}

/// Answers `GET /v1/demandes`; returns the request if it is not this one.
pub fn handle(request: Request, enabled: bool) -> Option<Request> {
    if request.url() != PATH || !enabled {
        return Some(request);
    }
    let list = HOME.get().map(|h| h.wishes.public()).unwrap_or_default();
    let body = serde_json::to_string(&list).unwrap_or_else(|_| "[]".into());
    let json = Header::from_bytes("Content-Type", "application/json").expect("valid header");
    let _ = request.respond(Response::from_string(body).with_header(json));
    None
}

/// Collects the requests of a peer (an older version answers 404).
pub async fn pull(client: &reqwest::Client, peer: SocketAddrV4) {
    let Some(home) = HOME.get() else {
        return;
    };
    let Ok(mut resp) = client
        .get(format!("http://{peer}{PATH}"))
        .send()
        .await
        .and_then(|r| r.error_for_status())
    else {
        return;
    };
    let mut raw = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        raw.extend_from_slice(&chunk);
        if raw.len() > MAX_BYTES {
            return;
        }
    }
    if let Ok(list) = serde_json::from_slice::<Vec<Wish>>(&raw) {
        home.wishes.receive(list);
    }
}
