//! Minimal HTTP client to talk to the TVs of the local network (UPnP
//! description and SOAP commands). The client for the rest of the service deliberately refuses
//! local addresses; this one on the contrary accepts ONLY private addresses
//! of the local network.

use std::io::{Read, Write};
use std::net::{IpAddr, SocketAddr, TcpStream};
use std::time::Duration;

use anyhow::{bail, Context};
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(4);
/// Response read at most (a device description is a few KB).
const MAX: u64 = 512 * 1024;

/// Private IPv4 address (192.168.x.x, 10.x.x.x, 172.16-31.x.x).
pub fn is_lan(ip: IpAddr) -> bool {
    matches!(ip, IpAddr::V4(v4) if v4.is_private())
}

/// Host and port of an `http://` address on the local network.
pub fn lan_addr(url: &Url) -> anyhow::Result<SocketAddr> {
    anyhow::ensure!(url.scheme() == "http", "Adresse de télé invalide.");
    let ip: IpAddr = url
        .host_str()
        .context("Adresse de télé invalide.")?
        .parse()
        .context("La télé doit être désignée par son adresse sur le réseau local.")?;
    anyhow::ensure!(
        is_lan(ip),
        "Seules les télés du réseau local sont acceptées."
    );
    Ok(SocketAddr::new(ip, url.port().unwrap_or(80)))
}

pub fn get(url: &str) -> anyhow::Result<String> {
    request("GET", url, &[], "")
}

pub fn post(url: &str, headers: &[(&str, &str)], body: &str) -> anyhow::Result<String> {
    request("POST", url, headers, body)
}

fn request(
    method: &str,
    url: &str,
    headers: &[(&str, &str)],
    body: &str,
) -> anyhow::Result<String> {
    let parsed = Url::parse(url).context("Adresse de télé invalide.")?;
    let addr = lan_addr(&parsed)?;
    let mut stream =
        TcpStream::connect_timeout(&addr, TIMEOUT).context("La télé ne répond pas.")?;
    stream.set_read_timeout(Some(TIMEOUT))?;
    stream.set_write_timeout(Some(TIMEOUT))?;
    let path = match parsed.query() {
        Some(q) => format!("{}?{q}", parsed.path()),
        None => parsed.path().to_owned(),
    };
    let mut head = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\nUser-Agent: VeldraMesh/1 UPnP/1.0 DLNADOC/1.50\r\nContent-Length: {}\r\n",
        body.len()
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes())?;
    stream.write_all(body.as_bytes())?;
    let mut raw = Vec::new();
    // A TV may keep the connection open: we take what has arrived.
    let _ = stream.take(MAX).read_to_end(&mut raw);
    parse(&raw)
}

/// Status, body (de-chunked if needed); an error for a status other than 2xx.
fn parse(raw: &[u8]) -> anyhow::Result<String> {
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .context("Réponse de la télé illisible.")?;
    let head = String::from_utf8_lossy(&raw[..split]);
    let mut body = raw[split + 4..].to_vec();
    let code: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .context("Réponse de la télé illisible.")?;
    let chunked = head.lines().any(|l| {
        l.to_ascii_lowercase().starts_with("transfer-encoding")
            && l.to_ascii_lowercase().contains("chunked")
    });
    if chunked {
        body = dechunk(&body);
    }
    let text = String::from_utf8_lossy(&body).into_owned();
    if !(200..300).contains(&code) {
        bail!("La télé a refusé la demande (code {code}).");
    }
    Ok(text)
}

fn dechunk(mut data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while let Some(eol) = data.windows(2).position(|w| w == b"\r\n") {
        let size = std::str::from_utf8(&data[..eol])
            .ok()
            .and_then(|s| usize::from_str_radix(s.split(';').next().unwrap_or("").trim(), 16).ok())
            .unwrap_or(0);
        data = &data[eol + 2..];
        if size == 0 || size > data.len() {
            out.extend_from_slice(&data[..size.min(data.len())]);
            break;
        }
        out.extend_from_slice(&data[..size]);
        data = data.get(size + 2..).unwrap_or_default();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_addresses_only() {
        assert!(lan_addr(&Url::parse("http://192.168.1.20:9197/desc.xml").unwrap()).is_ok());
        assert!(lan_addr(&Url::parse("http://8.8.8.8/x").unwrap()).is_err());
        assert!(lan_addr(&Url::parse("http://exemple.fr/x").unwrap()).is_err());
        assert!(lan_addr(&Url::parse("https://192.168.1.20/x").unwrap()).is_err());
    }

    #[test]
    fn responses() {
        let ok = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n<a/>\r\n0\r\n\r\n";
        assert_eq!(parse(ok).unwrap(), "<a/>");
        assert!(parse(b"HTTP/1.1 500 Internal\r\n\r\nx").is_err());
    }
}
