//! État d'un tracker pour un torrent : une demande « scrape » (BEP 48 pour
//! http/https, BEP 15 pour udp) donne le nombre de partageurs et de
//! téléchargeurs qu'il connaît, ou l'erreur qu'il renvoie.
//!
//! Faite seulement quand l'utilisateur clique sur « Vérifier » dans la
//! liste des trackers d'un torrent : jamais en tâche de fond. Elle respecte
//! le VPN (aucune demande s'il est coupé) et ne part que vers le tracker
//! lui-même, qui reçoit déjà les annonces du moteur pour ce torrent.

use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use serde::Serialize;
use tokio::net::UdpSocket;

use crate::bencode::{self, Value};

const TIMEOUT: Duration = Duration::from_secs(8);
const UDP_PROTOCOL: u64 = 0x0417_2710_1980;
/// Réponse HTTP lue au plus.
const MAX_BYTES: usize = 256 * 1024;

#[derive(Debug, Clone, Serialize, PartialEq, Default)]
pub struct TrackerState {
    pub url: String,
    /// Vrai si l'utilisateur l'a ajouté lui-même (on peut le retirer).
    pub personal: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seeders: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leechers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Date de la vérification (secondes), absente si jamais vérifié.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<u64>,
}

/// Partageurs et téléchargeurs connus du tracker, ou une erreur lisible.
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

/// Adresse de scrape d'une adresse d'annonce (BEP 48) : le dernier morceau
/// du chemin doit commencer par « announce ».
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
    // L'empreinte brute, encodée octet par octet (pas de UTF-8 possible).
    let encoded: String = hash.iter().map(|b| format!("%{b:02X}")).collect();
    let query = match url.query() {
        Some(q) if !q.is_empty() => format!("{q}&info_hash={encoded}"),
        _ => format!("info_hash={encoded}"),
    };
    url.set_query(Some(&query));
    let client = crate::vpn::client()
        .timeout(TIMEOUT)
        .redirect(reqwest::redirect::Policy::limited(3))
        .build()
        .map_err(|e| e.to_string())?;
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

/// Lit `d5:filesd20:<empreinte>d8:completei…e10:incompletei…eeee`.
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
    let local = crate::vpn::bind_ip().unwrap_or(Ipv4Addr::UNSPECIFIED);
    let socket = UdpSocket::bind((local, 0))
        .await
        .map_err(|e| e.to_string())?;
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

/// Envoie et attend la réponse, deux essais (l'UDP peut se perdre).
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
        reply[8..16].try_into().expect("8 octets"),
    ))
}

pub fn parse_udp_scrape(reply: &[u8], tid: u32) -> Result<(u32, u32), String> {
    if let Some(e) = udp_error(reply) {
        return Err(e);
    }
    if reply.len() < 20 || reply[..4] != 2u32.to_be_bytes() || reply[4..8] != tid.to_be_bytes() {
        return Err("Réponse du tracker illisible.".into());
    }
    let n = |at: usize| u32::from_be_bytes(reply[at..at + 4].try_into().expect("4 octets"));
    // Partageurs, téléchargements terminés, téléchargeurs.
    Ok((n(8), n(16)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresse_de_scrape() {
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
    fn lit_les_reponses() {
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
}
