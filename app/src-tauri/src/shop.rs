//! Shop: relay to the local API of the service, and address scheme
//! `boutique://localhost/<id>` (`http://boutique.localhost/<id>` on
//! Windows) that serves the page the files of installed backgrounds and the
//! screenshots of software. Only the Shop's image and video types
//! go through; nothing is ever interpreted or executed.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::http::{Request, Response, StatusCode};
use veldra_core::local_api;
use veldra_core::shop::{is_hex, SERVABLE_MIMES};

use crate::commands::CommandResult;
use crate::proxy::{service, service_timeout};

const UNKNOWN: &str = "Article introuvable.";
/// Publishing software builds its torrent: this can take a while.
const PUBLISH_TIMEOUT: Duration = Duration::from_secs(3600);
const FILE_TIMEOUT: Duration = Duration::from_secs(60);
/// A file read stays in memory for a while: a video is requested in
/// chunks (`Range`) and must not be re-read entirely each time.
const CACHE_FOR: Duration = Duration::from_secs(60);

fn check_id(id: &str) -> CommandResult<()> {
    is_hex(id, 32)
        .then_some(())
        .ok_or_else(|| UNKNOWN.to_owned())
}

fn encode(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tauri::command]
pub async fn shop_list(form: Option<String>, q: Option<String>) -> CommandResult<Value> {
    let form = form.unwrap_or_default();
    let q = q.unwrap_or_default();
    let path = format!("/v1/boutique?forme={}&q={}", encode(&form), encode(&q));
    service("GET", path, None).await
}

#[tauri::command]
pub async fn shop_preview(id: String) -> CommandResult<Value> {
    check_id(&id)?;
    service("GET", format!("/v1/boutique/{id}/apercu"), None).await
}

#[tauri::command]
pub async fn shop_install(id: String) -> CommandResult<Value> {
    check_id(&id)?;
    service("POST", format!("/v1/boutique/{id}/installer"), None).await
}

/// Downloads the screenshots of a software item (when opening its listing).
#[tauri::command]
pub async fn shop_screenshots(id: String) -> CommandResult<Value> {
    check_id(&id)?;
    service("POST", format!("/v1/boutique/{id}/captures"), None).await
}

#[tauri::command]
pub async fn shop_auto(id: String, auto: bool) -> CommandResult<Value> {
    check_id(&id)?;
    let body = json!({ "auto": auto });
    service("POST", format!("/v1/boutique/{id}/auto"), Some(body)).await
}

#[tauri::command]
pub async fn shop_uninstall(id: String) -> CommandResult<Value> {
    check_id(&id)?;
    service("DELETE", format!("/v1/boutique/{id}"), None).await
}

#[tauri::command]
pub async fn shop_hide(id: String, hidden: bool) -> CommandResult<Value> {
    check_id(&id)?;
    let body = json!({ "hidden": hidden });
    service("POST", format!("/v1/boutique/{id}/masquer"), Some(body)).await
}

#[tauri::command]
pub async fn shop_hide_author(key: String, hidden: bool) -> CommandResult<Value> {
    if !is_hex(&key, 64) {
        return Err("Auteur inconnu.".into());
    }
    let body = json!({ "hidden": hidden });
    let path = format!("/v1/boutique/auteur/{key}/masquer");
    service("POST", path, Some(body)).await
}

#[tauri::command]
pub async fn shop_publish(payload: Value) -> CommandResult<Value> {
    let path = "/v1/boutique/publier".to_owned();
    service_timeout("POST", path, Some(payload), PUBLISH_TIMEOUT).await
}

#[tauri::command]
pub async fn shop_installed() -> CommandResult<Value> {
    service("GET", "/v1/boutique/installes".into(), None).await
}

type Cached = (String, Instant, String, Arc<Vec<u8>>);
static CACHE: Mutex<Option<Cached>> = Mutex::new(None);

/// Service address for a scheme path: `/<id>` or
/// `/<id>/capture/<n>`.
fn service_path(path: &str) -> Option<String> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    match parts.as_slice() {
        [id] if is_hex(id, 32) => Some(format!("/v1/boutique/{id}/fichier")),
        [id, "capture", n]
            if is_hex(id, 32) && n.len() == 1 && n.as_bytes()[0].is_ascii_digit() =>
        {
            Some(format!("/v1/boutique/{id}/capture/{n}"))
        }
        _ => None,
    }
}

fn fetch(path: &str) -> Option<(String, Arc<Vec<u8>>)> {
    if let Ok(cache) = CACHE.lock() {
        if let Some((p, at, mime, bytes)) = cache.as_ref() {
            if p == path && at.elapsed() < CACHE_FOR {
                return Some((mime.clone(), bytes.clone()));
            }
        }
    }
    let (mime, bytes) = local_api::request_with_timeout("GET", path, None, FILE_TIMEOUT).ok()?;
    let mime = mime.split(';').next().unwrap_or_default().trim().to_owned();
    if !SERVABLE_MIMES.contains(&mime.as_str()) {
        return None;
    }
    let bytes = Arc::new(bytes);
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some((path.to_owned(), Instant::now(), mime.clone(), bytes.clone()));
    }
    Some((mime, bytes))
}

/// Requested range (`Range: bytes=a-b`, `a-` or `-n`), bounds included.
fn range(header: &str, len: usize) -> Option<(usize, usize)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || len == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => (len.saturating_sub(n.parse::<usize>().ok()?), len - 1),
        (a, "") => (a.parse().ok()?, len - 1),
        (a, b) => (a.parse().ok()?, b.parse::<usize>().ok()?.min(len - 1)),
    };
    (start <= end && start < len).then_some((start, end))
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = code;
    r
}

/// Answers a request of the `boutique` scheme.
pub fn respond(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some((mime, bytes)) = service_path(request.uri().path()).and_then(|p| fetch(&p)) else {
        return status(StatusCode::NOT_FOUND);
    };
    let len = bytes.len();
    let asked = request
        .headers()
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(|h| range(h, len));
    let (code, body, content_range) = match asked {
        None => (StatusCode::OK, bytes.as_ref().clone(), None),
        Some(Some((a, b))) => (
            StatusCode::PARTIAL_CONTENT,
            bytes[a..=b].to_vec(),
            Some(format!("bytes {a}-{b}/{len}")),
        ),
        Some(None) => {
            let mut r = status(StatusCode::RANGE_NOT_SATISFIABLE);
            if let Ok(v) = format!("bytes */{len}").parse() {
                r.headers_mut().insert("Content-Range", v);
            }
            return r;
        }
    };
    let mut builder = Response::builder()
        .status(code)
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .header("Content-Security-Policy", "default-src 'none'")
        .header("Accept-Ranges", "bytes");
    if let Some(cr) = content_range {
        builder = builder.header("Content-Range", cr);
    }
    builder
        .body(body)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_paths() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(
            service_path(&format!("/{id}")).unwrap(),
            format!("/v1/boutique/{id}/fichier")
        );
        assert!(service_path(&format!("/{id}/capture/2")).is_some());
        assert!(service_path(&format!("/{id}/capture/12")).is_none());
        assert!(service_path("/../../v1/settings").is_none());
        assert!(service_path(&format!("/{id}/apercu")).is_none());
    }

    #[test]
    fn ranges() {
        assert_eq!(range("bytes=0-", 10), Some((0, 9)));
        assert_eq!(range("bytes=2-4", 10), Some((2, 4)));
        assert_eq!(range("bytes=5-99", 10), Some((5, 9)));
        assert_eq!(range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(range("bytes=10-", 10), None);
        assert_eq!(range("bytes=0-1,4-5", 10), None);
    }
}
