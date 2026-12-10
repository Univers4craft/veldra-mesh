//! State of a tracker for a torrent: a "scrape" request (BEP 48 for
//! http/https, BEP 15 for udp) gives the number of sharers and
//! downloaders it knows, or the error it returns.
//!
//! Done only when the user clicks "Check" in the
//! torrent's tracker list: never in the background. It respects
//! the VPN (no request if it is down) and only goes to the tracker
//! itself, which already receives the engine's announces for this torrent. Only
//! public addresses are queried (a received listing cannot make us
//! call the local network), and UDP is bound to the VPN adapter.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::Serialize;
use tokio::net::UdpSocket;

use veldra_core::network::is_public_ip;

use crate::bencode::{self, Value};

const TIMEOUT: Duration = Duration::from_secs(8);
const UDP_PROTOCOL: u64 = 0x0417_2710_1980;
/// HTTP response read, at most.
const MAX_BYTES: usize = 256 * 1024;
const LOCAL: &str = "Tracker sur une adresse locale : pas vérifié.";

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TrackerState {
    pub url: String,
    /// True if the user added it themselves (it can be removed).
    pub personal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seeders: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leechers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Date of the check (seconds), absent if never checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<u64>,
}

/// Sharers and downloaders known to the tracker, or a readable error.
pub async fn scrape(url: &str, hash: &[u8; 20]) -> Result<(u32, u32), String> {
    if crate::vpn::is_cut() {
        return Err("VPN coupé : rien ne sort de ce PC.".into());
    }
    let parsed = url::Url::parse(url).map_err(|_| "Adresse illisible.".to_owned())?;
    let job = async {
        match parsed.scheme() {
            "udp" => udp(&parsed, hash).await,
            "http" | "https" => http(&parsed, hash).await,
            _ => Err("Type de tracker non pris en charge.".into()),
        }
    };
    tokio::time::timeout(TIMEOUT * 2, job)
        .await
        .unwrap_or_else(|_| Err("Pas de réponse du tracker.".into()))
}

/// Scrape address of an announce address (BEP 48): the last piece
/// of the path must start with "announce".
pub fn scrape_url(announce: &url::Url) -> Option<url::Url> {
    let mut url = announce.clone();
    let path = url.path().to_owned();
    let (dir, last) = path.rsplit_once('/')?;
    let rest = last.strip_prefix("announce")?;
    url.set_path(&format!("{dir}/scrape{rest}"));
    Some(url)
}

async fn http(announce: &url::Url, hash: &[u8; 20]) -> Result<(u32, u32), String> {
    let mut url = scrape_url(announce)
        .ok_or_else(|| "Ce tracker ne donne pas son état (pas de « scrape »).".to_owned())?;
    // The raw fingerprint, encoded byte by byte (no UTF-8 possible).
    let encoded: String = hash.iter().map(|b| format!("%{b:02X}")).collect();
    let query = match url.query() {
        Some(q) if !q.is_empty() => format!("{q}&info_hash={encoded}"),
        _ => format!("info_hash={encoded}"),
    };
    url.set_query(Some(&query));
    // The address can come from a received listing: only public
    // addresses, checked after the DNS resolution and at each redirect
    // (no request to the user's local network).
    if !crate::safe_http::url_allowed(&url) {
        return Err(LOCAL.into());
    }
    let client = crate::safe_http::client(TIMEOUT).map_err(|e| e.to_string())?;
    let mut response = client
        .get(url.as_str())
        .send()
        .await
        .map_err(|e| format!("Tracker injoignable ({}).", short_error(&e)))?;
    if !response.status().is_success() {
        return Err(format!("Le tracker répond {}.", response.status().as_u16()));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| e.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > MAX_BYTES {
            return Err("Réponse du tracker trop longue.".into());
        }
    }
    parse_http(&body, hash)
}

fn short_error(e: &reqwest::Error) -> &'static str {
    if e.is_timeout() {
        "délai dépassé"
    } else if e.is_connect() {
        "connexion refusée"
    } else {
        "erreur réseau"
    }
}

/// Reads `d5:filesd20:<fingerprint>d8:completei…e10:incompletei…eeee`.
pub fn parse_http(body: &[u8], hash: &[u8; 20]) -> Result<(u32, u32), String> {
    let value = bencode::decode(body).map_err(|_| "Réponse du tracker illisible.".to_owned())?;
    let Value::Dict(top) = value else {
        return Err("Réponse du tracker illisible.".into());
    };
    if let Some(Value::Bytes(reason)) = top.get(&b"failure reason"[..]) {
        return Err(format!(
            "Le tracker refuse : {}",
            String::from_utf8_lossy(reason)
                .chars()
                .take(200)
                .collect::<String>()
        ));
    }
    let Some(Value::Dict(files)) = top.get(&b"files"[..]) else {
        return Err("Réponse du tracker illisible.".into());
    };
    let Some(Value::Dict(entry)) = files.get(&hash[..]) else {
        return Ok((0, 0));
    };
    let int = |k: &[u8]| match entry.get(k) {
        Some(Value::Int(n)) => u32::try_from(*n).unwrap_or(0),
        _ => 0,
    };
    Ok((int(b"complete"), int(b"incomplete")))
}

async fn udp(announce: &url::Url, hash: &[u8; 20]) -> Result<(u32, u32), String> {
    let host = announce
        .host_str()
        .ok_or_else(|| "Adresse illisible.".to_owned())?;
    let port = announce
        .port()
        .ok_or_else(|| "Port du tracker manquant.".to_owned())?;
    let address: SocketAddr = tokio::net::lookup_host((host, port))
        .await
        .map_err(|_| "Nom du tracker introuvable.".to_owned())?
        .find(SocketAddr::is_ipv4)
        .ok_or_else(|| "Le tracker n'a pas d'adresse IPv4.".to_owned())?;
    if !is_public_ip(address.ip()) {
        return Err(LOCAL.into());
    }
    let socket = udp_socket().map_err(|e| e.to_string())?;
    socket.connect(address).await.map_err(|e| e.to_string())?;

    let tid = transaction_id();
    let mut ask = Vec::with_capacity(16);
    ask.extend_from_slice(&UDP_PROTOCOL.to_be_bytes());
    ask.extend_from_slice(&0u32.to_be_bytes());
    ask.extend_from_slice(&tid.to_be_bytes());
    let reply = exchange(&socket, &ask).await?;
    let connection = parse_udp_connect(&reply, tid)?;

    let tid = transaction_id();
    let mut ask = Vec::with_capacity(36);
    ask.extend_from_slice(&connection.to_be_bytes());
    ask.extend_from_slice(&2u32.to_be_bytes());
    ask.extend_from_slice(&tid.to_be_bytes());
    ask.extend_from_slice(hash);
    let reply = exchange(&socket, &ask).await?;
    parse_udp_scrape(&reply, tid)
}

/// UDP socket that starts from the VPN's address and, on Linux and macOS, bound to
/// its adapter: nothing can go out through the normal connection, even with a VPN
/// that does not take the whole route (like the torrent engine).
fn udp_socket() -> std::io::Result<UdpSocket> {
    let local = crate::vpn::bind_ip().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let socket = socket2::Socket::new(
        socket2::Domain::IPV4,
        socket2::Type::DGRAM,
        Some(socket2::Protocol::UDP),
    )?;
    crate::vpn::bind_socket(socket2::SockRef::from(&socket), false)?;
    socket.bind(&SocketAddr::from((local, 0)).into())?;
    socket.set_nonblocking(true)?;
    UdpSocket::from_std(socket.into())
}

/// Sends and waits for the reply, two attempts (UDP can get lost).
async fn exchange(socket: &UdpSocket, ask: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = vec![0u8; 2048];
    for _ in 0..2 {
        socket.send(ask).await.map_err(|e| e.to_string())?;
        if let Ok(Ok(n)) = tokio::time::timeout(TIMEOUT / 2, socket.recv(&mut buf)).await {
            buf.truncate(n);
            return Ok(buf);
        }
    }
    Err("Pas de réponse du tracker.".into())
}

fn transaction_id() -> u32 {
    use rand_core::{OsRng, RngCore};
    OsRng.next_u32()
}

fn udp_error(reply: &[u8]) -> Option<String> {
    (reply.len() >= 8 && reply[..4] == 3u32.to_be_bytes()).then(|| {
        format!(
            "Le tracker refuse : {}",
            String::from_utf8_lossy(&reply[8..])
                .chars()
                .take(200)
                .collect::<String>()
        )
    })
}

pub fn parse_udp_connect(reply: &[u8], tid: u32) -> Result<u64, String> {
    if let Some(e) = udp_error(reply) {
        return Err(e);
    }
    if reply.len() < 16 || reply[..4] != 0u32.to_be_bytes() || reply[4..8] != tid.to_be_bytes() {
        return Err("Réponse du tracker illisible.".into());
    }
    Ok(u64::from_be_bytes(
        reply[8..16].try_into().expect("8 bytes"),
    ))
}

pub fn parse_udp_scrape(reply: &[u8], tid: u32) -> Result<(u32, u32), String> {
    if let Some(e) = udp_error(reply) {
        return Err(e);
    }
    if reply.len() < 20 || reply[..4] != 2u32.to_be_bytes() || reply[4..8] != tid.to_be_bytes() {
        return Err("Réponse du tracker illisible.".into());
    }
    let n = |at: usize| u32::from_be_bytes(reply[at..at + 4].try_into().expect("4 bytes"));
    // Sharers, completed downloads, downloaders.
    Ok((n(8), n(16)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrape_address() {
        let s = |u: &str| scrape_url(&url::Url::parse(u).unwrap()).map(|u| u.to_string());
        assert_eq!(
            s("http://t.example/announce").as_deref(),
            Some("http://t.example/scrape")
        );
        assert_eq!(
            s("https://t.example/abc123/announce.php?pk=x").as_deref(),
            Some("https://t.example/abc123/scrape.php?pk=x")
        );
        assert_eq!(s("http://t.example/a"), None);
    }

    #[test]
    fn reads_the_responses() {
        let hash = [7u8; 20];
        let mut body = b"d5:filesd20:".to_vec();
        body.extend_from_slice(&hash);
        body.extend_from_slice(b"d8:completei12e10:downloadedi50e10:incompletei3eeee");
        assert_eq!(parse_http(&body, &hash), Ok((12, 3)));
        assert_eq!(parse_http(b"d5:filesdee", &hash), Ok((0, 0)));
        assert!(parse_http(b"d14:failure reason7:refuseee", &hash)
            .unwrap_err()
            .contains("refuse"));
        assert!(parse_http(b"<html>", &hash).is_err());

        let mut connect = 0u32.to_be_bytes().to_vec();
        connect.extend_from_slice(&9u32.to_be_bytes());
        connect.extend_from_slice(&77u64.to_be_bytes());
        assert_eq!(parse_udp_connect(&connect, 9), Ok(77));
        assert!(parse_udp_connect(&connect, 8).is_err());

        let mut scrape = 2u32.to_be_bytes().to_vec();
        scrape.extend_from_slice(&5u32.to_be_bytes());
        for n in [40u32, 100, 6] {
            scrape.extend_from_slice(&n.to_be_bytes());
        }
        assert_eq!(parse_udp_scrape(&scrape, 5), Ok((40, 6)));
        let mut refused = 3u32.to_be_bytes().to_vec();
        refused.extend_from_slice(&5u32.to_be_bytes());
        refused.extend_from_slice(b"torrent inconnu");
        assert!(parse_udp_scrape(&refused, 5)
            .unwrap_err()
            .contains("torrent inconnu"));
    }

    #[test]
    fn local_trackers_never_queried() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        // A real local server: it must receive no request.
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let port = server.server_addr().to_ip().unwrap().port();
        let hash = [7u8; 20];
        for url in [
            format!("http://127.0.0.1:{port}/announce"),
            format!("http://localhost:{port}/announce"),
            "http://192.168.1.1/announce".to_owned(),
            "udp://127.0.0.1:6969/announce".to_owned(),
            "udp://10.0.0.1:6969/announce".to_owned(),
        ] {
            let result = rt.block_on(scrape(&url, &hash));
            assert!(result.is_err(), "{url}");
        }
        assert!(server
            .recv_timeout(std::time::Duration::from_millis(50))
            .unwrap()
            .is_none());
    }

    #[test]
    fn usable_udp_socket() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        rt.block_on(async {
            let socket = udp_socket().unwrap();
            let peer = UdpSocket::bind("127.0.0.1:0").await.unwrap();
            socket.connect(peer.local_addr().unwrap()).await.unwrap();
            socket.send(b"ok").await.unwrap();
            let mut buf = [0u8; 4];
            let (n, _) = peer.recv_from(&mut buf).await.unwrap();
            assert_eq!(&buf[..n], b"ok");
        });
    }
}
