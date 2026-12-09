//! Schéma d'adresse `media://localhost/<empreinte>/<n>`
//! (`http://media.localhost/…` sous Windows) : fichiers des
//! téléchargements pour la visionneuse close et la lecture pendant le
//! téléchargement. Les octets viennent du service par morceaux (`Range`),
//! le moteur faisant venir en priorité les passages demandés.
//!
//! Seuls les types vidéo, audio, image, PDF et texte brut passent, avec une
//! politique de sécurité qui interdit tout script : un fichier n'est jamais
//! exécuté, ni confié à un programme du système.

use std::time::Duration;

use serde_json::Value;
use tauri::http::{Request, Response, StatusCode};
use veldra_core::local_api::{self, ClientError};

use crate::commands::CommandResult;
use crate::proxy::service;

/// Le service attend jusqu'à 40 s les morceaux pas encore reçus.
const TIMEOUT: Duration = Duration::from_secs(60);
/// Fichier demandé sans plage (image, PDF, texte) : servi en entier
/// jusqu'à cette taille.
const WHOLE_MAX: u64 = 256 * 1024 * 1024;
const SERVABLE: [&str; 5] = [
    "video/",
    "audio/",
    "image/",
    "application/pdf",
    "text/plain",
];

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Fichiers d'un téléchargement, avec leur progression.
#[tauri::command]
pub async fn torrent_files(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 40) {
        return Err("Téléchargement introuvable.".into());
    }
    service("GET", format!("/v1/torrents/{id}/fichiers"), None).await
}

/// Santé détaillée d'un téléchargement (morceaux, pairs, verdict).
#[tauri::command]
pub async fn torrent_detail(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 40) {
        return Err("Téléchargement introuvable.".into());
    }
    service("GET", format!("/v1/torrents/{id}/sante"), None).await
}

/// `/<empreinte>/<n>` ou `/<empreinte>/<n>/compat/<langue>` (copie lisible
/// préparée par FFmpeg) → (empreinte, n, langue de la copie).
fn target(path: &str) -> Option<(String, usize, Option<String>)> {
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let (hash, n, compat) = match parts.as_slice() {
        [hash, n] => (*hash, *n, None),
        [hash, n, "compat", lang]
            if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) =>
        {
            (*hash, *n, Some((*lang).to_owned()))
        }
        _ => return None,
    };
    (is_hex(hash, 40) && n.len() <= 6)
        .then(|| {
            n.parse()
                .ok()
                .map(|n| (hash.to_ascii_lowercase(), n, compat))
        })
        .flatten()
}

/// État de la copie lisible d'une vidéo (POST : la préparer).
#[tauri::command]
pub async fn compat_status(
    id: String,
    index: usize,
    lang: String,
    start: bool,
) -> CommandResult<Value> {
    if !is_hex(&id, 40) || !(lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase())) {
        return Err("Téléchargement introuvable.".into());
    }
    let method = if start { "POST" } else { "GET" };
    service(
        method,
        format!("/v1/lisible/{id}/{index}?langue={lang}"),
        None,
    )
    .await
}

/// FFmpeg présent ? (`install` : le télécharger).
#[tauri::command]
pub async fn ffmpeg_status(install: bool) -> CommandResult<Value> {
    service(
        if install { "POST" } else { "GET" },
        "/v1/ffmpeg".into(),
        None,
    )
    .await
}

/// Plage demandée `bytes=a-` ou `bytes=a-b` (pas de plage « depuis la fin »).
fn range(header: &str) -> Option<(u64, Option<u64>)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let start = a.trim().parse().ok()?;
    let end = match b.trim() {
        "" => None,
        b => Some(b.parse().ok()?),
    };
    end.map_or(true, |e| e >= start).then_some((start, end))
}

/// `bytes a-b/total` → (a, b, total).
fn content_range(value: &str) -> Option<(u64, u64, u64)> {
    let (span, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let (a, b) = span.split_once('-')?;
    Some((a.parse().ok()?, b.parse().ok()?, total.parse().ok()?))
}

struct Piece {
    mime: String,
    start: u64,
    end: u64,
    total: u64,
    bytes: Vec<u8>,
}

fn fetch(
    hash: &str,
    n: usize,
    compat: Option<&str>,
    start: u64,
    end: Option<u64>,
) -> Result<Piece, StatusCode> {
    let mut path = format!("/v1/torrents/{hash}/lire/{n}?debut={start}");
    if let Some(lang) = compat {
        path.push_str(&format!("&compat={lang}"));
    }
    if let Some(end) = end {
        path.push_str(&format!("&fin={end}"));
    }
    let (mime, cr, bytes) = match local_api::request_range(&path, TIMEOUT) {
        Ok(r) => r,
        Err(ClientError::Refused(_)) => return Err(StatusCode::NOT_FOUND),
        Err(_) => return Err(StatusCode::SERVICE_UNAVAILABLE),
    };
    if !SERVABLE.iter().any(|p| mime.starts_with(p)) {
        return Err(StatusCode::UNSUPPORTED_MEDIA_TYPE);
    }
    let (start, end, total) = match content_range(&cr) {
        Some(r) => r,
        // Fichier vide.
        None if bytes.is_empty() => (0, 0, 0),
        None => return Err(StatusCode::BAD_GATEWAY),
    };
    Ok(Piece {
        mime,
        start,
        end,
        total,
        bytes,
    })
}

/// Fichier entier (demande sans plage), morceau par morceau.
fn whole(hash: &str, n: usize, compat: Option<&str>) -> Result<Piece, StatusCode> {
    let mut first = fetch(hash, n, compat, 0, None)?;
    if first.total > WHOLE_MAX {
        return Err(StatusCode::PAYLOAD_TOO_LARGE);
    }
    while (first.bytes.len() as u64) < first.total {
        let next = fetch(hash, n, compat, first.bytes.len() as u64, None)?;
        if next.bytes.is_empty() {
            return Err(StatusCode::BAD_GATEWAY);
        }
        first.bytes.extend_from_slice(&next.bytes);
    }
    first.end = first.total.saturating_sub(1);
    Ok(first)
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = code;
    r
}

/// Répond à une demande du schéma `media`.
pub fn respond(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some((hash, n, compat)) = target(request.uri().path()) else {
        return status(StatusCode::NOT_FOUND);
    };
    let asked = request
        .headers()
        .get("range")
        .and_then(|v| v.to_str().ok())
        .map(range);
    let (code, piece) = match asked {
        None => (StatusCode::OK, whole(&hash, n, compat.as_deref())),
        Some(Some((start, end))) => (
            StatusCode::PARTIAL_CONTENT,
            fetch(&hash, n, compat.as_deref(), start, end),
        ),
        Some(None) => return status(StatusCode::RANGE_NOT_SATISFIABLE),
    };
    let piece = match piece {
        Ok(p) => p,
        Err(code) => return status(code),
    };
    let mut builder = Response::builder()
        .status(code)
        .header("Content-Type", &piece.mime)
        .header("X-Content-Type-Options", "nosniff")
        // Ouvert directement, rien ne s'y exécute.
        .header("Content-Security-Policy", "default-src 'none'; sandbox")
        .header("Cache-Control", "no-store")
        .header("Accept-Ranges", "bytes");
    if code == StatusCode::PARTIAL_CONTENT {
        builder = builder.header(
            "Content-Range",
            format!("bytes {}-{}/{}", piece.start, piece.end, piece.total),
        );
    }
    builder
        .body(piece.bytes)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses() {
        let h = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(target(&format!("/{h}/3")), Some((h.to_owned(), 3, None)));
        assert_eq!(
            target(&format!("/{h}/3/compat/fr")),
            Some((h.to_owned(), 3, Some("fr".to_owned())))
        );
        assert!(target(&format!("/{h}/3/compat/../x")).is_none());
        assert!(target(&format!("/{h}/x")).is_none());
        assert!(target("/../v1/settings/1").is_none());
        assert!(target(&format!("/{h}/1/../2")).is_none());
    }

    #[test]
    fn ranges() {
        assert_eq!(range("bytes=0-"), Some((0, None)));
        assert_eq!(range("bytes=10-19"), Some((10, Some(19))));
        assert_eq!(range("bytes=-500"), None);
        assert_eq!(range("bytes=9-3"), None);
        assert_eq!(range("bytes=0-1,4-5"), None);
        assert_eq!(content_range("bytes 0-99/1000"), Some((0, 99, 1000)));
    }
}
