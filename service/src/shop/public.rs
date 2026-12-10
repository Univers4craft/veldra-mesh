//! Public part of the Shop, on the peers server:
//! - `GET /v1/boutique`: index of known articles (id, version, date);
//! - `GET /v1/boutique/article/<id>`: a signed article;
//! - `GET /v1/boutique/paquet/<sha256>`: a package, if it is here;
//! - `GET /v1/boutique/retraits`: the signed plugin revocation list.
//!
//! We relay the articles of others so that they spread.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tiny_http::{Header, Request, Response};
use veldra_core::shop::is_hex;

use super::fetch::IndexEntry;
use super::Shop;

/// Packages sent at the same time, at most: each has its own thread.
const MAX_SENDING: usize = 4;

/// Answers the `/v1/boutique…` routes; returns the request if it is not
/// one of them. `enabled`: exchange with peers is allowed.
pub fn handle(shop: &Arc<Shop>, request: Request, enabled: bool) -> Option<Request> {
    let url = request.url().to_owned();
    if url != "/v1/boutique" && !url.starts_with("/v1/boutique/") {
        return Some(request);
    }
    let not_found = || Response::from_string("{}").with_status_code(404);
    if !enabled {
        let _ = request.respond(not_found());
        return None;
    }
    if url == "/v1/boutique" {
        let index: Vec<IndexEntry> = shop
            .store()
            .articles
            .values()
            .map(|s| IndexEntry {
                id: s.item.body.id.clone(),
                version: s.item.body.version,
                published_at: s.item.body.published_at,
            })
            .collect();
        let body = serde_json::to_string(&index).unwrap_or_default();
        let _ = request.respond(Response::from_string(body).with_header(json()));
        return None;
    }
    if url == "/v1/boutique/retraits" {
        let _ = match shop.revocations_json() {
            Some(body) => request.respond(Response::from_string(body).with_header(json())),
            None => request.respond(not_found()),
        };
        return None;
    }
    if let Some(id) = url.strip_prefix("/v1/boutique/article/") {
        let item = is_hex(id, 32)
            .then(|| shop.store().get(id).cloned())
            .flatten();
        let _ = match item {
            Some(item) => request.respond(
                Response::from_string(serde_json::to_string(&item).unwrap_or_default())
                    .with_header(json()),
            ),
            None => request.respond(not_found()),
        };
        return None;
    }
    let sha = url.strip_prefix("/v1/boutique/paquet/").unwrap_or_default();
    let file = (is_hex(sha, 64) && shop.store().is_listed(sha))
        .then(|| std::fs::File::open(shop.package_path(sha)).ok())
        .flatten();
    let Some(file) = file else {
        let _ = request.respond(not_found());
        return None;
    };
    if shop.serving.fetch_add(1, Ordering::SeqCst) >= MAX_SENDING {
        shop.serving.fetch_sub(1, Ordering::SeqCst);
        let _ = request.respond(Response::from_string("").with_status_code(503));
        return None;
    }
    // A large file does not block the other requests.
    let b = shop.clone();
    std::thread::spawn(move || {
        let content_type =
            Header::from_bytes("Content-Type", "application/octet-stream").expect("valid header");
        let _ = request.respond(Response::from_file(file).with_header(content_type));
        b.serving.fetch_sub(1, Ordering::SeqCst);
    });
    None
}

fn json() -> Header {
    Header::from_bytes("Content-Type", "application/json").expect("valid header")
}
