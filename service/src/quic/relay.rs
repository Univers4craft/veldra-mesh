//! Iroh relays run by the Veldra instances themselves, without any n0 server.
//!
//! A Veldra reachable from the Internet (open port, public IP, VPS,
//! headless relay) runs an Iroh relay on its listing port
//! (TCP, behind the front door, see `front`) and announces itself at the
//! relay rendezvous on the mainline DHT. A PC behind a CGNAT finds
//! relays there, registers with them, and the others reach it through them (then try
//! hole punching to go direct).
//!
//! The relay only sees QUIC packets encrypted end to end. The UDP
//! port "listings + 5" (47817) is used for address discovery (QAD): everyone
//! learns their public address there, useful for hole punching.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use iroh::RelayUrl;
use mainline::{Dht, Id};

/// UDP address discovery port: relay port + 5.
pub const QAD_OFFSET: u16 = 5;
const PREFIX: &str = "veldra:relais-iroh:v1:";
/// Relayed throughput per client (social exchanges are light).
const CLIENT_BPS: u32 = 2 * 1024 * 1024;

/// DHT address of the relay rendezvous for a date (YYYY-MM-DD) and a
/// network word (see `crate::rendezvous`). Empty word: public rendezvous.
/// With a word, a relay PC no longer announces itself at the public rendezvous (which
/// would give its address to anyone) and no longer looks for its relays there:
/// only the Veldra instances with the same word find each other.
pub fn info_hash_for(date: &str, network_key: &str) -> [u8; 20] {
    let value = if network_key.is_empty() {
        format!("{PREFIX}{date}")
    } else {
        format!("{PREFIX}mot:{network_key}:{date}")
    };
    sha1_smol::Sha1::from(value).digest().bytes()
}

/// Address of a Veldra relay: plain HTTP on the listing port. The
/// relayed traffic is already encrypted by QUIC, TLS would add nothing.
pub fn url_for(addr: SocketAddrV4) -> Option<RelayUrl> {
    format!("http://{}:{}/", addr.ip(), addr.port())
        .parse()
        .ok()
}

/// Iroh setting of a Veldra relay (with its address discovery).
pub fn config_for(url: RelayUrl) -> iroh::RelayConfig {
    let port = url.port().unwrap_or(80).saturating_add(QAD_OFFSET);
    iroh::RelayConfig::new(url, Some(iroh_relay::RelayQuicConfig::new(port)))
}

/// Accepts a relay address coming from another peer: HTTP, public IPv4
/// and explicit port only (never a name or the local network).
pub fn parse_url(raw: &str, allow_local: bool) -> Option<RelayUrl> {
    let url: url::Url = raw.parse().ok()?;
    if url.scheme() != "http" || url.path() != "/" || url.query().is_some() {
        return None;
    }
    let Some(url::Host::Ipv4(ip)) = url.host() else {
        return None;
    };
    let port = url.port()?;
    if port < 1024 || !(allow_local || veldra_core::network::is_public_ipv4(ip)) {
        return None;
    }
    url_for(SocketAddrV4::new(ip, port))
}

/// Local relay running (kept alive here) and its internal HTTP address.
#[derive(Default)]
pub struct Local {
    server: Mutex<Option<(iroh_relay::server::Server, SocketAddr)>>,
}

impl Local {
    /// Internal HTTP address of the relay, if it is running.
    pub fn http(&self) -> Option<SocketAddr> {
        self.server.lock().ok()?.as_ref().map(|(_, a)| *a)
    }

    pub fn running(&self) -> bool {
        self.http().is_some()
    }

    /// Starts the relay (only once). `qad`: public UDP address for
    /// address discovery; without it, the relay still relays.
    pub async fn start(&self, qad: Option<SocketAddr>) -> anyhow::Result<()> {
        if self.running() {
            return Ok(());
        }
        let server = match spawn(qad).await {
            Ok(s) => s,
            Err(e) if qad.is_some() => {
                eprintln!("Iroh relay: address discovery impossible ({e:#}), relay only");
                spawn(None).await?
            }
            Err(e) => return Err(e),
        };
        let http = server
            .http_addr()
            .ok_or_else(|| anyhow::anyhow!("relais sans adresse HTTP"))?;
        if let Ok(mut s) = self.server.lock() {
            *s = Some((server, http));
        }
        Ok(())
    }
}

async fn spawn(qad: Option<SocketAddr>) -> anyhow::Result<iroh_relay::server::Server> {
    let mut relay = iroh_relay::server::RelayConfig::new((Ipv4Addr::LOCALHOST, 0));
    relay.limits.client_rx = Some(iroh_relay::server::ClientRateLimit::new(
        NonZeroU32::new(CLIENT_BPS).expect("non-zero"),
    ));
    relay.key_cache_capacity = Some(4096);
    let mut config = iroh_relay::server::ServerConfig::default();
    config.relay = Some(relay);
    if let Some(addr) = qad {
        let mut quic = iroh_relay::server::QuicConfig::new(addr);
        quic.server_config = Some(self_signed()?);
        config.quic = Some(quic);
    }
    Ok(iroh_relay::server::Server::spawn(config).await?)
}

/// Self-signed certificate for address discovery. Veldra clients
/// do not verify it (see `AnyCert`): the answer is only an observed IP
/// address, with no secret, and connections between peers have their own
/// authentication (Iroh keys).
fn self_signed() -> anyhow::Result<rustls::ServerConfig> {
    let cert = rcgen::generate_simple_self_signed(vec!["relais.veldra".to_string()])?;
    let key = rustls::pki_types::PrivateKeyDer::from(rustls::pki_types::PrivatePkcs8KeyDer::from(
        cert.signing_key.serialize_der(),
    ));
    Ok(
        rustls::ServerConfig::builder_with_provider(iroh_relay::tls::default_provider())
            .with_protocol_versions(&[&rustls::version::TLS13])?
            .with_no_client_auth()
            .with_single_cert(vec![cert.cert.der().clone()], key)?,
    )
}

/// TLS verifier that accepts any certificate. It is only used to talk to
/// Veldra relays (address discovery), whose certificate is self-signed.
#[derive(Debug)]
pub struct AnyCert(pub Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for AnyCert {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &self.0.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// Announces itself at today's relay rendezvous (blocking thread).
#[allow(deprecated)]
pub fn announce(dht: &Dht, port: u16, network_key: &str) {
    let target = Id::from(info_hash_for(&crate::rendezvous::today_utc(), network_key));
    if let Err(e) = dht.announce_peer(target, Some(port)) {
        eprintln!("Iroh relay: DHT announce failed: {e}");
    }
}

/// Relays announced today and yesterday (the day changes at midnight UTC), except
/// this PC itself (blocking thread).
pub fn discover(dht: &Dht, own_port: u16, network_key: &str) -> Vec<SocketAddrV4> {
    let today = crate::rendezvous::today_utc();
    let yesterday = crate::rendezvous::yesterday_utc();
    let mut found = Vec::new();
    for date in [today, yesterday] {
        let target = Id::from(info_hash_for(&date, network_key));
        for peer in crate::node::others_at(dht, target, own_port) {
            if veldra_core::network::is_public_ipv4(*peer.ip())
                && peer.port() >= 1024
                && !found.contains(&peer)
            {
                found.push(peer);
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_addresses_accepted() {
        assert!(parse_url("http://8.8.8.8:47812/", false).is_some());
        assert!(parse_url("http://8.8.8.8:47812", false).is_some());
        assert!(parse_url("https://8.8.8.8:47812/", false).is_none());
        assert!(parse_url("http://192.168.1.2:47812/", false).is_none());
        assert!(parse_url("http://127.0.0.1:47812/", false).is_none());
        assert!(parse_url("http://127.0.0.1:47812/", true).is_some());
        assert!(parse_url("http://relais.example.org:47812/", false).is_none());
        assert!(parse_url("http://8.8.8.8/", false).is_none());
        assert!(parse_url("http://8.8.8.8:47812/x", false).is_none());
    }

    #[test]
    fn one_relay_rendezvous_per_day() {
        assert_ne!(
            info_hash_for("2026-12-05", ""),
            info_hash_for("2026-12-06", "")
        );
        assert_ne!(
            info_hash_for("2026-12-05", ""),
            crate::rendezvous::info_hash_for("2026-12-05", "")
        );
    }

    #[test]
    fn network_word_also_moves_the_relay_rendezvous() {
        assert_eq!(
            info_hash_for("2026-12-05", ""),
            sha1_smol::Sha1::from("veldra:relais-iroh:v1:2026-12-05")
                .digest()
                .bytes(),
            "without a word, nothing changes for the public network"
        );
        let public = info_hash_for("2026-12-05", "");
        let a = info_hash_for("2026-12-05", "tilleul");
        assert_ne!(public, a);
        assert_ne!(a, info_hash_for("2026-12-05", "platane"));
        assert_ne!(a, crate::rendezvous::info_hash_for("2026-12-05", "tilleul"));
    }

    #[test]
    fn address_discovery_is_at_port_plus_five() {
        let url = url_for("8.8.8.8:47812".parse().unwrap()).unwrap();
        assert_eq!(config_for(url).quic.unwrap().port, 47817);
    }
}
