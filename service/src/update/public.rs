//! Public part: what the other Veldra instances can request from this PC.

use std::sync::Arc;

use tiny_http::{Header, Request, Response};
use veldra_core::release::is_sha256;

use super::Updater;

/// Answers the `/v1/maj…` routes; returns the request if it is not one of them.
pub fn handle(updater: &Arc<Updater>, request: Request) -> Option<Request> {
    let url = request.url().to_owned();
    if url == "/v1/maj" {
        let response = match updater.release() {
            Some(r) => Response::from_string(serde_json::to_string(&r).unwrap_or_default())
                .with_header(json()),
            None => Response::from_string("{}")
                .with_status_code(404)
                .with_header(json()),
        };
        let _ = request.respond(response);
        return None;
    }
    let Some(sha) = url.strip_prefix("/v1/maj/fichier/") else {
        return Some(request);
    };
    // Only the files of the known version are served.
    let listed = updater.release().is_some_and(|r| {
        r.body
            .packages
            .iter()
            .any(|p| p.files.iter().any(|f| f.sha256 == sha))
    });
    let file = (is_sha256(sha) && listed)
        .then(|| updater.file(sha))
        .flatten()
        .and_then(|p| std::fs::File::open(p).ok());
    // A large file does not block the other requests.
    std::thread::spawn(move || {
        let _ = match file {
            Some(f) => request.respond(Response::from_file(f)),
            None => request.respond(Response::from_string("").with_status_code(404)),
        };
    });
    None
}

fn json() -> Header {
    Header::from_bytes("Content-Type", "application/json").expect("valid header")
}
