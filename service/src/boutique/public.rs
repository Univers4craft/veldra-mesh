//! Partie publique de la Boutique, sur le serveur des pairs :
//! - `GET /v1/boutique` : index des articles connus (id, version, date) ;
//! - `GET /v1/boutique/article/<id>` : un article signé ;
//! - `GET /v1/boutique/paquet/<sha256>` : un paquet, s'il est ici ;
//! - `GET /v1/boutique/retraits` : la liste de retrait des plugins, signée.
//!
//! On relaie les articles des autres pour qu'ils se répandent.

use std::sync::atomic::Ordering;
use std::sync::Arc;

use tiny_http::{Header, Request, Response};
use veldra_core::boutique::is_hex;

use super::fetch::IndexEntry;
use super::Boutique;

/// Paquets envoyés en même temps, au plus : chacun a son propre fil.
const MAX_SENDING: usize = 4;

/// Répond aux routes `/v1/boutique…` ; rend la requête si elle n'en est
/// pas une. `enabled` : l'échange avec les pairs est permis.
pub fn handle(boutique: &Arc<Boutique>, request: Request, enabled: bool) -> Option<Request> {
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
        let index: Vec<IndexEntry> = boutique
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
        let _ = match boutique.retraits_json() {
            Some(body) => request.respond(Response::from_string(body).with_header(json())),
            None => request.respond(not_found()),
        };
        return None;
    }
    if let Some(id) = url.strip_prefix("/v1/boutique/article/") {
        let item = is_hex(id, 32)
            .then(|| boutique.store().get(id).cloned())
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
    let file = (is_hex(sha, 64) && boutique.store().is_listed(sha))
        .then(|| std::fs::File::open(boutique.package_path(sha)).ok())
        .flatten();
    let Some(file) = file else {
        let _ = request.respond(not_found());
        return None;
    };
    if boutique.serving.fetch_add(1, Ordering::SeqCst) >= MAX_SENDING {
        boutique.serving.fetch_sub(1, Ordering::SeqCst);
        let _ = request.respond(Response::from_string("").with_status_code(503));
        return None;
    }
    // Un gros fichier ne bloque pas les autres demandes.
    let b = boutique.clone();
    std::thread::spawn(move || {
        let octets =
            Header::from_bytes("Content-Type", "application/octet-stream").expect("en-tête valide");
        let _ = request.respond(Response::from_file(file).with_header(octets));
        b.serving.fetch_sub(1, Ordering::SeqCst);
    });
    None
}

fn json() -> Header {
    Header::from_bytes("Content-Type", "application/json").expect("en-tête valide")
}
