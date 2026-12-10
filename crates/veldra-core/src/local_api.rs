//! Local API between the graphical client and the background service.
//!
//! The service requires a random token, stored in a file readable only by the
//! user. Another account on the PC, or a web page, therefore cannot
//! query the service. It listens on all network cards
//! (`listen_address`) so that Prowlarr (in Docker, on a NAS) can reach
//! the Torznab API, but any request not coming from 127.0.0.1 is
//! refused, except the Torznab search (separate key, local network only).
//!
//! Before sending the token, the client checks that it really is the service
//! listening (see `CHALLENGE_PATH`): another program that took the
//! port while the service was stopped therefore never receives the token.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::time::Duration;

use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::{fsutil, paths};

/// Fixed port: it also guarantees that only one service runs at a time.
pub const PORT: u16 = 47_811;
pub const STATUS_PATH: &str = "/v1/status";
/// Challenge that the service answers without a token: `?n=<32 hexadecimals>`, answer
/// `{"preuve": …}` (see `challenge_answer`).
pub const CHALLENGE_PATH: &str = "/v1/defi";
/// Answer of the API while the service is starting (before it is ready).
pub const STARTING: &str = "Le service démarre…";

/// Address where the client reaches the service (always on this PC).
pub fn address() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT)
}

/// Listening address of the service: all cards, for the Torznab API
/// from the local network. The rest of the API only answers to 127.0.0.1.
pub fn listen_address() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT)
}

/// Network state as displayed by the "Network and activity" panel.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NetStatus {
    /// "connexion", "connecte" or "hors_ligne".
    pub state: String,
    /// DHT nodes known in the routing table.
    pub dht_nodes: u32,
    /// Estimate of the size of the worldwide DHT network.
    pub dht_size: u64,
    /// Addresses announced at the day's rendezvous point (DHT). Some
    /// are old announcements or unreachable PCs: this is not the
    /// number of people online (see `online`).
    pub peers: u32,
    /// Users of other PCs online right now (recent presence),
    /// as on the "Mesh" page. Filled in by the local API.
    #[serde(default)]
    pub online: u32,
    /// True if other nodes cannot reach us (router, firewall).
    pub firewalled: bool,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub uptime_secs: u64,
    pub version: String,
    /// Build number of the service (see `release::current_build`).
    #[serde(default)]
    pub build: u64,
    /// Port opening by the router: "desactive", "recherche",
    /// "ouvert" or "echec".
    #[serde(default)]
    pub upnp: String,
    /// Reason for a failure of automatic opening, to display as is.
    #[serde(default)]
    pub upnp_detail: String,
    /// Number of your shares that another user is waiting for.
    #[serde(default)]
    pub wanted_shares: u32,
    /// Peers reached through Iroh right now.
    #[serde(default)]
    pub iroh_peers: u32,
    /// Of which those that only go through a relay (closed router, CGNAT).
    #[serde(default)]
    pub iroh_relayed: u32,
    /// This PC serves as an Iroh relay for others.
    #[serde(default)]
    pub iroh_relay: bool,
    /// Memory used by the service, in bytes (Linux; 0 = unknown).
    #[serde(default)]
    pub memory_bytes: u64,
}

/// Answer to challenge `nonce`: only someone who knows the token can compute it, and
/// it reveals nothing about the token.
pub fn challenge_answer(token: &str, nonce: &str) -> String {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(b"veldra-mesh api locale v1"), token.as_bytes())
        .expand(format!("defi:{nonce}").as_bytes(), &mut out)
        .expect("32 octets sont dans les limites de HKDF");
    hex::encode(out)
}

/// Valid challenge: 32 hexadecimal characters.
pub fn is_nonce(nonce: &str) -> bool {
    nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Serialize, Deserialize)]
pub struct ChallengeReply {
    #[serde(rename = "preuve")]
    pub proof: String,
}

/// Reads the token, or creates it at the first launch of the service.
pub fn load_or_create_token() -> std::io::Result<String> {
    if let Ok(token) = read_token() {
        return Ok(token);
    }
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    fsutil::write_private(&paths::api_token_file(), token.as_bytes())?;
    Ok(token)
}

pub fn read_token() -> std::io::Result<String> {
    let token = std::fs::read_to_string(paths::api_token_file())?;
    Ok(token.trim().to_owned())
}

#[derive(Debug)]
pub enum ClientError {
    /// The service does not answer: stopped or not yet installed.
    Unreachable,
    /// The service is reachable but did not answer in time: it is working
    /// (big import). This is not a stop: never restart it for that.
    Busy,
    /// Unexpected answer.
    Protocol,
    /// The service refused the request, with a message for the user.
    Refused(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Unreachable => f.write_str("Le service d'arrière-plan ne répond pas."),
            ClientError::Busy => f.write_str(BUSY),
            ClientError::Protocol => f.write_str("Réponse inattendue du service."),
            ClientError::Refused(m) if !m.is_empty() => f.write_str(m),
            ClientError::Refused(_) => f.write_str("Demande refusée par le service."),
        }
    }
}

/// Service reachable but too busy to answer in time.
pub const BUSY: &str = "Le service est très occupé (import en cours)…";

/// Asks the service for the network state.
pub fn fetch_status() -> Result<NetStatus, ClientError> {
    let body = request("GET", STATUS_PATH, None)?;
    serde_json::from_slice(&body).map_err(|_| ClientError::Protocol)
}

/// Usual response delay of the service.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Generic call: returns the JSON body of the response.
pub fn request(method: &str, path: &str, body: Option<&[u8]>) -> Result<Vec<u8>, ClientError> {
    request_with_timeout(method, path, body, DEFAULT_TIMEOUT).map(|(_, payload)| payload)
}

/// Like `request`, with another delay, and the type (`Content-Type`) of the
/// response in addition to its body: for Shop files.
pub fn request_with_timeout(
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(String, Vec<u8>), ClientError> {
    let token = read_token().map_err(|_| ClientError::Unreachable)?;
    check_server(&token)?;
    let (head, payload) = send(
        method,
        path,
        Some(&token),
        body.unwrap_or_default(),
        timeout,
    )?;
    Ok((header(&head, "content-type"), payload))
}

/// Chunk of a downloaded file (read during the download):
/// type, served range (`Content-Range`) and bytes.
pub fn request_range(
    path: &str,
    timeout: Duration,
) -> Result<(String, String, Vec<u8>), ClientError> {
    let token = read_token().map_err(|_| ClientError::Unreachable)?;
    check_server(&token)?;
    let (head, payload) = send("GET", path, Some(&token), &[], timeout)?;
    Ok((
        header(&head, "content-type"),
        header(&head, "content-range"),
        payload,
    ))
}

/// Value of a response header (empty if missing).
fn header(head: &str, name: &str) -> String {
    head.lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_default()
}

/// Challenge response delay: the service answers it without waiting for its other
/// requests.
const CHALLENGE_TIMEOUT: Duration = Duration::from_secs(3);

/// Checks that the program listening on the port knows the token, without
/// giving it the token. Otherwise the token is not sent.
fn check_server(token: &str) -> Result<(), ClientError> {
    let mut nonce = [0u8; 16];
    OsRng.fill_bytes(&mut nonce);
    let nonce = hex::encode(nonce);
    let path = format!("{CHALLENGE_PATH}?n={nonce}");
    let (_, payload) = send("GET", &path, None, &[], CHALLENGE_TIMEOUT).map_err(|e| match e {
        ClientError::Unreachable => ClientError::Unreachable,
        ClientError::Busy => ClientError::Busy,
        _ => ClientError::Protocol,
    })?;
    let reply: ChallengeReply =
        serde_json::from_slice(&payload).map_err(|_| ClientError::Protocol)?;
    if constant_time_eq(&reply.proof, &challenge_answer(token, &nonce)) {
        Ok(())
    } else {
        Err(ClientError::Protocol)
    }
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Minimal HTTP/1.0 request: the service is local, no need to bring in a
/// full HTTP client. Without `token`, the request goes without a token (challenge).
fn send(
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
    timeout: Duration,
) -> Result<(String, Vec<u8>), ClientError> {
    // Returns the raw headers and the body.
    let mut stream = TcpStream::connect_timeout(&address().into(), Duration::from_millis(800))
        .map_err(|_| ClientError::Unreachable)?;
    stream.set_read_timeout(Some(timeout)).ok();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n{auth}\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body))
        .map_err(|_| ClientError::Unreachable)?;

    let mut raw = Vec::new();
    if let Err(e) = stream.read_to_end(&mut raw) {
        return Err(match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => ClientError::Busy,
            _ => ClientError::Protocol,
        });
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(ClientError::Protocol)?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let payload = raw[split + 4..].to_vec();
    let code = raw
        .get(9..12)
        .and_then(|c| std::str::from_utf8(c).ok())
        .and_then(|c| c.parse::<u16>().ok());
    match code {
        Some(200) => Ok((head, payload)),
        Some(_) => Err(ClientError::Refused(
            serde_json::from_slice::<ApiError>(&payload)
                .map(|e| e.error)
                .unwrap_or_default(),
        )),
        None => Err(ClientError::Protocol),
    }
}

/// Body of an error response from the service.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_response_depends_on_token_and_challenge() {
        let nonce = "0123456789abcdef0123456789abcdef";
        let answer = challenge_answer("jeton", nonce);
        assert_eq!(answer, challenge_answer("jeton", nonce));
        assert_ne!(answer, challenge_answer("autre", nonce));
        assert_ne!(answer, challenge_answer("jeton", &"f".repeat(32)));
        assert!(!answer.contains("jeton"));
        assert!(is_nonce(nonce));
        assert!(!is_nonce("xyz"));
        assert!(!is_nonce(&"g".repeat(32)));
    }
}
