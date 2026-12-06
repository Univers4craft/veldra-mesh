//! Relais Iroh tenus par les Veldra eux-mêmes, sans aucun serveur de n0.
//!
//! Un Veldra joignable depuis Internet (port ouvert, IP publique, VPS,
//! relais headless) fait tourner un relais Iroh sur son port de fiches
//! (TCP, derrière la porte d'entrée, voir `front`) et s'annonce au
//! rendez-vous des relais du DHT mainline. Un PC derrière un CGNAT y trouve
//! des relais, s'y inscrit, et les autres le joignent par là (puis tentent
//! le hole punching pour passer en direct).
//!
//! Le relais ne voit que des paquets QUIC chiffrés de bout en bout. Le port
//! UDP « fiches + 5 » (47817) sert à la découverte d'adresse (QAD) : chacun
//! y apprend son adresse publique, utile au hole punching.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use iroh::RelayUrl;
use mainline::{Dht, Id};

/// Port UDP de découverte d'adresse : port du relais + 5.
pub const QAD_OFFSET: u16 = 5;
const PREFIX: &str = "veldra:relais-iroh:v1:";
/// Débit relayé par client (les échanges sociaux sont légers).
const CLIENT_BPS: u32 = 2 * 1024 * 1024;

/// Adresse DHT du rendez-vous des relais pour une date (AAAA-MM-JJ) et un
/// mot de réseau (voir `crate::rendezvous`). Mot vide : rendez-vous public.
/// Avec un mot, un PC relais ne s'annonce plus au rendez-vous public (qui
/// donnerait son adresse à n'importe qui) et n'y cherche plus ses relais :
/// seuls les Veldra qui ont le même mot se retrouvent.
pub fn info_hash_for(date: &str, network_key: &str) -> [u8; 20] {
    let value = if network_key.is_empty() {
        format!("{PREFIX}{date}")
    } else {
        format!("{PREFIX}mot:{network_key}:{date}")
    };
    sha1_smol::Sha1::from(value).digest().bytes()
}

/// Adresse d'un relais Veldra : HTTP simple sur le port de fiches. Le
/// trafic relayé est déjà chiffré par QUIC, TLS n'apporterait rien.
pub fn url_for(addr: SocketAddrV4) -> Option<RelayUrl> {
    format!("http://{}:{}/", addr.ip(), addr.port())
        .parse()
        .ok()
}

/// Réglage Iroh d'un relais Veldra (avec sa découverte d'adresse).
pub fn config_for(url: RelayUrl) -> iroh::RelayConfig {
    let port = url.port().unwrap_or(80).saturating_add(QAD_OFFSET);
    iroh::RelayConfig::new(url, Some(iroh_relay::RelayQuicConfig::new(port)))
}

/// Accepte une adresse de relais venue d'un autre pair : HTTP, IPv4
/// publique et port explicite seulement (jamais un nom ni le réseau local).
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

/// Relais local en marche (gardé vivant ici) et son adresse HTTP interne.
#[derive(Default)]
pub struct Local {
    server: Mutex<Option<(iroh_relay::server::Server, SocketAddr)>>,
}

impl Local {
    /// Adresse HTTP interne du relais, s'il tourne.
    pub fn http(&self) -> Option<SocketAddr> {
        self.server.lock().ok()?.as_ref().map(|(_, a)| *a)
    }

    pub fn running(&self) -> bool {
        self.http().is_some()
    }

    /// Démarre le relais (une seule fois). `qad` : adresse UDP publique de
    /// découverte d'adresse ; sans elle, le relais relaie quand même.
    pub async fn start(&self, qad: Option<SocketAddr>) -> anyhow::Result<()> {
        if self.running() {
            return Ok(());
        }
        let server = match spawn(qad).await {
            Ok(s) => s,
            Err(e) if qad.is_some() => {
                eprintln!("relais Iroh : découverte d'adresse impossible ({e:#}), relais seul");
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
        NonZeroU32::new(CLIENT_BPS).expect("non nul"),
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

/// Certificat auto-signé pour la découverte d'adresse. Les clients Veldra
/// ne le vérifient pas (voir `AnyCert`) : la réponse n'est qu'une adresse
/// IP observée, sans secret, et les connexions entre pairs ont leur propre
/// authentification (clés Iroh).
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

/// Vérificateur TLS qui accepte tout certificat. Il ne sert qu'à parler aux
/// relais Veldra (découverte d'adresse), dont le certificat est auto-signé.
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

/// S'annonce au rendez-vous des relais du jour (fil bloquant).
#[allow(deprecated)]
pub fn announce(dht: &Dht, port: u16, network_key: &str) {
    let target = Id::from(info_hash_for(&crate::rendezvous::today_utc(), network_key));
    if let Err(e) = dht.announce_peer(target, Some(port)) {
        eprintln!("relais Iroh : annonce au DHT impossible : {e}");
    }
}

/// Relais annoncés aujourd'hui et hier (le jour change à minuit UTC), sauf
/// ce PC lui-même (fil bloquant).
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
    fn adresses_de_relais_acceptees() {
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
    fn un_rendez_vous_de_relais_par_jour() {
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
    fn le_mot_de_reseau_deplace_aussi_le_rendez_vous_des_relais() {
        assert_eq!(
            info_hash_for("2026-12-05", ""),
            sha1_smol::Sha1::from("veldra:relais-iroh:v1:2026-12-05")
                .digest()
                .bytes(),
            "sans mot, rien ne change pour le réseau public"
        );
        let public = info_hash_for("2026-12-05", "");
        let a = info_hash_for("2026-12-05", "tilleul");
        assert_ne!(public, a);
        assert_ne!(a, info_hash_for("2026-12-05", "platane"));
        assert_ne!(a, crate::rendezvous::info_hash_for("2026-12-05", "tilleul"));
    }

    #[test]
    fn la_decouverte_d_adresse_est_au_port_plus_cinq() {
        let url = url_for("8.8.8.8:47812".parse().unwrap()).unwrap();
        assert_eq!(config_for(url).quic.unwrap().port, 47817);
    }
}
