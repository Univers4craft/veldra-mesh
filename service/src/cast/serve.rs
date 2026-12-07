//! Serveur de vidéos pour les télés du réseau local. La télé lit la vidéo
//! à une adresse secrète et temporaire (`/<jeton>/<nom>`), par plages
//! (`Range`) pour pouvoir avancer et reculer. Seuls les appareils du réseau
//! local sont servis, et seulement les fichiers envoyés depuis Veldra.

use std::collections::HashMap;
use std::io::Read;
use std::net::IpAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use rand_core::{OsRng, RngCore};
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};
use veldra_core::network::CAST_PORT;

use crate::torrent::files::kind_of;
use crate::torrent::Engine;

/// Une adresse donnée à la télé reste valable ce temps-là.
const VALID_FOR: Duration = Duration::from_secs(12 * 3600);
/// Lectures servies en même temps, au plus (une télé en ouvre quelques-unes).
const MAX_READING: usize = 32;
static READING: AtomicUsize = AtomicUsize::new(0);

struct Grant {
    torrent: String,
    index: usize,
    /// Copie lisible (langue du son) au lieu du fichier d'origine.
    compat: Option<String>,
    expires: Instant,
}

fn grants() -> &'static Mutex<HashMap<String, Grant>> {
    static G: OnceLock<Mutex<HashMap<String, Grant>>> = OnceLock::new();
    G.get_or_init(Mutex::default)
}

/// Démarre le serveur (une fois) et renvoie son port.
pub fn ensure(engine: &Engine) -> anyhow::Result<u16> {
    static PORT: OnceLock<u16> = OnceLock::new();
    if let Some(p) = PORT.get() {
        return Ok(*p);
    }
    let server = Server::http(("0.0.0.0", CAST_PORT))
        .or_else(|_| Server::http(("0.0.0.0", 0)))
        .map_err(|e| anyhow::anyhow!("Impossible d'ouvrir le serveur pour la télé : {e}"))?;
    let port = server
        .server_addr()
        .to_ip()
        .map(|a| a.port())
        .unwrap_or(CAST_PORT);
    let engine = engine.clone();
    std::thread::Builder::new()
        .name("tele".into())
        .spawn(move || {
            for request in server.incoming_requests() {
                // Un appareil du réseau qui ouvre des connexions sans fin ne
                // crée pas un fil pour chacune.
                if READING.load(Ordering::Relaxed) >= MAX_READING {
                    status(request, 503);
                    continue;
                }
                let engine = engine.clone();
                READING.fetch_add(1, Ordering::Relaxed);
                // Une télé garde la connexion pendant tout le film.
                let spawned = std::thread::Builder::new()
                    .name("tele-lecture".into())
                    .spawn(move || {
                        answer(&engine, request);
                        READING.fetch_sub(1, Ordering::Relaxed);
                    });
                if spawned.is_err() {
                    READING.fetch_sub(1, Ordering::Relaxed);
                }
            }
        })?;
    Ok(*PORT.get_or_init(|| port))
}

/// Nouvelle adresse secrète pour un fichier.
pub fn grant(torrent: &str, index: usize, compat: Option<&str>) -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    let mut g = grants().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    g.retain(|_, v| v.expires > now);
    g.insert(
        token.clone(),
        Grant {
            torrent: torrent.to_owned(),
            index,
            compat: compat.map(str::to_owned),
            expires: now + VALID_FOR,
        },
    );
    token
}

fn status(request: Request, code: u16) {
    let _ = request.respond(Response::empty(StatusCode(code)));
}

fn answer(engine: &Engine, request: Request) {
    let local = request
        .remote_addr()
        .is_some_and(|a| super::http::is_lan(a.ip()) || a.ip() == IpAddr::from([127, 0, 0, 1]));
    if !local || !matches!(request.method(), Method::Get | Method::Head) {
        return status(request, 403);
    }
    let token = request
        .url()
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or_default()
        .to_owned();
    let target = {
        let g = grants().lock().unwrap_or_else(|e| e.into_inner());
        g.get(&token)
            .filter(|v| v.expires > Instant::now())
            .map(|v| (v.torrent.clone(), v.index, v.compat.clone()))
    };
    let Some((torrent, index, compat)) = target else {
        return status(request, 404);
    };
    let ready = compat
        .as_deref()
        .and_then(|lang| crate::compat::ready(&torrent, index, lang));
    let (mime, total) = match &ready {
        Some(path) => match std::fs::metadata(path) {
            Ok(m) => ("video/mp4", m.len()),
            Err(_) => return status(request, 404),
        },
        None => {
            let Some(file) = engine
                .files(&torrent)
                .ok()
                .and_then(|f| f.into_iter().nth(index))
            else {
                return status(request, 404);
            };
            let Some(mime) = kind_of(std::path::Path::new(&file.path)).1 else {
                return status(request, 415);
            };
            (mime, file.size)
        }
    };
    let asked = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Range"))
        .map(|h| range(h.value.as_str(), total));
    let (code, start, end) = match asked {
        None => (200, 0, total.saturating_sub(1)),
        Some(Some((a, b))) => (206, a, b),
        Some(None) => return status(request, 416),
    };
    let len = if total == 0 { 0 } else { end - start + 1 };
    let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("en-tête valide");
    let mut headers = vec![
        header("Content-Type", mime),
        header("Accept-Ranges", "bytes"),
        header("transferMode.dlna.org", "Streaming"),
        header(
            "contentFeatures.dlna.org",
            "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000",
        ),
    ];
    if code == 206 {
        headers.push(header(
            "Content-Range",
            &format!("bytes {start}-{end}/{total}"),
        ));
    }
    let reader = Pieces {
        ready,
        engine: engine.clone(),
        torrent,
        index,
        pos: start,
        end: start + len,
        buf: Vec::new(),
        at: 0,
    };
    let _ = request.respond(Response::new(
        StatusCode(code),
        headers,
        reader,
        Some(len as usize),
        None,
    ));
}

/// Plage `bytes=a-b`, `a-` ou `-n`, bornes incluses.
fn range(header: &str, total: u64) -> Option<(u64, u64)> {
    let spec = header.trim().strip_prefix("bytes=")?;
    if spec.contains(',') || total == 0 {
        return None;
    }
    let (a, b) = spec.split_once('-')?;
    let (start, end) = match (a.trim(), b.trim()) {
        ("", n) => (total.saturating_sub(n.parse().ok()?), total - 1),
        (a, "") => (a.parse().ok()?, total - 1),
        (a, b) => (a.parse().ok()?, b.parse::<u64>().ok()?.min(total - 1)),
    };
    (start <= end && start < total).then_some((start, end))
}

/// Lit le fichier morceau par morceau, à mesure que la télé le demande.
struct Pieces {
    ready: Option<std::path::PathBuf>,
    engine: Engine,
    torrent: String,
    index: usize,
    pos: u64,
    /// Fin exclue.
    end: u64,
    buf: Vec<u8>,
    at: usize,
}

impl Read for Pieces {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.buf.len() {
            if self.pos >= self.end {
                return Ok(0);
            }
            let chunk = match &self.ready {
                Some(path) => crate::torrent::files::read_ready(path, self.pos, Some(self.end - 1)),
                None => {
                    self.engine
                        .read_file(&self.torrent, self.index, self.pos, Some(self.end - 1))
                }
            }
            .map_err(std::io::Error::other)?;
            if chunk.bytes.is_empty() {
                return Ok(0);
            }
            self.pos += chunk.bytes.len() as u64;
            self.buf = chunk.bytes;
            self.at = 0;
        }
        let n = out.len().min(self.buf.len() - self.at);
        out[..n].copy_from_slice(&self.buf[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plages() {
        assert_eq!(range("bytes=0-", 10), Some((0, 9)));
        assert_eq!(range("bytes=-3", 10), Some((7, 9)));
        assert_eq!(range("bytes=4-99", 10), Some((4, 9)));
        assert_eq!(range("bytes=10-", 10), None);
    }

    #[test]
    fn jetons_differents() {
        assert_ne!(grant("a", 0, None), grant("a", 0, None));
    }
}
