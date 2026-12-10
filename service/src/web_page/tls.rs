//! HTTPS of the public web page: a small TLS relay in front of the internal
//! HTTP server (127.0.0.1 only).
//!
//! The certificate is created once, specific to this server, and kept in its
//! data (`page-web-cert.der`, `page-web-cle.der`, readable by this account
//! only). It is signed by no one: the browser warns on the first
//! visit, and the application shows its fingerprint so it can be recognized.
//!
//! Each accepted connection opens a connection to the internal server;
//! its local port is recorded with the real address of the browser, which
//! `client_of` hands to the internal server (attempts limited by address).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use sha2::{Digest, Sha256};
use tokio::net::{TcpListener, TcpStream};
use veldra_core::{fsutil, paths};

const CERT_FILE: &str = "page-web-cert.der";
const KEY_FILE: &str = "page-web-cle.der";
/// Connections open at the same time, at most.
const MAX_CONNECTIONS: usize = 128;
/// TLS handshake: beyond this, the connection is closed.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

/// Local port of the internal connection → real address of the browser.
fn clients() -> &'static Mutex<HashMap<u16, IpAddr>> {
    static C: OnceLock<Mutex<HashMap<u16, IpAddr>>> = OnceLock::new();
    C.get_or_init(Mutex::default)
}

/// Real address behind a connection coming from the TLS relay.
pub fn client_of(from: SocketAddr) -> Option<IpAddr> {
    if !from.ip().is_loopback() {
        return None;
    }
    clients()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&from.port())
        .copied()
}

/// Certificate and key (DER), created on first need.
fn certificate() -> std::io::Result<(Vec<u8>, Vec<u8>)> {
    let data = paths::data_dir();
    let (cert_path, key_path) = (data.join(CERT_FILE), data.join(KEY_FILE));
    if let (Ok(cert), Ok(key)) = (std::fs::read(&cert_path), std::fs::read(&key_path)) {
        if !cert.is_empty() && !key.is_empty() {
            return Ok((cert, key));
        }
    }
    let made = rcgen::generate_simple_self_signed(vec![
        "veldra-mesh".to_string(),
        "localhost".to_string(),
    ])
    .map_err(std::io::Error::other)?;
    let cert = made.cert.der().to_vec();
    let key = made.signing_key.serialize_der();
    fsutil::write_private(&cert_path, &cert)?;
    fsutil::write_private(&key_path, &key)?;
    eprintln!("web page: HTTPS certificate created");
    Ok((cert, key))
}

/// SHA-256 fingerprint of the certificate ("AB:CD:…"), if it exists.
pub fn fingerprint() -> Option<String> {
    let cert = std::fs::read(paths::data_dir().join(CERT_FILE)).ok()?;
    Some(format_fingerprint(&cert))
}

fn format_fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

fn config() -> std::io::Result<rustls::ServerConfig> {
    let (cert, key) = certificate()?;
    let provider = iroh_relay::tls::default_provider();
    rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(std::io::Error::other)?
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert)],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key)),
        )
        .map_err(std::io::Error::other)
}

/// Listens over HTTPS on `port` (all addresses) and relays to `inner`.
pub fn start(port: u16, inner: SocketAddr) -> std::io::Result<()> {
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config()?));
    let listener =
        std::net::TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port))?;
    listener.set_nonblocking(true)?;
    std::thread::Builder::new()
        .name("page-web-tls".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("page-web-tls")
                .enable_all()
                .build()
            {
                Ok(r) => r,
                Err(e) => return eprintln!("web page: HTTPS stopped: {e}"),
            };
            runtime.block_on(serve(listener, inner, acceptor));
        })?;
    Ok(())
}

async fn serve(
    listener: std::net::TcpListener,
    inner: SocketAddr,
    acceptor: tokio_rustls::TlsAcceptor,
) {
    let Ok(listener) = TcpListener::from_std(listener) else {
        return;
    };
    static OPEN: AtomicUsize = AtomicUsize::new(0);
    loop {
        let Ok((socket, from)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(100)).await;
            continue;
        };
        if OPEN.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
            continue;
        }
        OPEN.fetch_add(1, Ordering::Relaxed);
        let acceptor = acceptor.clone();
        tokio::spawn(async move {
            relay(socket, from.ip(), inner, acceptor).await;
            OPEN.fetch_sub(1, Ordering::Relaxed);
        });
    }
}

async fn relay(
    socket: TcpStream,
    client: IpAddr,
    inner: SocketAddr,
    acceptor: tokio_rustls::TlsAcceptor,
) {
    let Ok(Ok(mut tls)) = tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(socket)).await
    else {
        return;
    };
    let Ok(mut backend) = TcpStream::connect(inner).await else {
        return;
    };
    let Ok(local) = backend.local_addr() else {
        return;
    };
    let ip = match client {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(client, IpAddr::V4),
        v4 => v4,
    };
    clients()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(local.port(), ip);
    let _ = tokio::io::copy_bidirectional(&mut tls, &mut backend).await;
    clients()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&local.port());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn readable_fingerprint() {
        let f = format_fingerprint(b"x");
        assert_eq!(f.len(), 32 * 3 - 1);
        assert!(f.contains(':'));
    }
}
