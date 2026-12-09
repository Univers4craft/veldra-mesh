//! Ouverture automatique des ports par la box (UPnP), si l'utilisateur l'a
//! choisie dans Réglages > Réseau. Les ouvertures durent une heure et sont
//! renouvelées toutes les 20 minutes ; couper l'option les retire.

use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use igd_next::{Gateway, PortMappingProtocol, SearchOptions};
use veldra_core::network::{default_gateway, NetworkSettings};
use veldra_core::settings::Settings;

use crate::node::SharedStatus;

const CHECK_EVERY: Duration = Duration::from_secs(30);
const RENEW_EVERY: Duration = Duration::from_secs(20 * 60);
const LEASE_SECS: u32 = 3_600;
const DESCRIPTION: &str = "Veldra Mesh";

/// Les ports à ouvrir : protocole, numéro.
fn ports(n: &NetworkSettings) -> [(PortMappingProtocol, u16); 3] {
    [
        (PortMappingProtocol::TCP, n.torrent_port),
        (PortMappingProtocol::TCP, n.listing_port),
        (PortMappingProtocol::UDP, n.dht_port),
    ]
}

/// Ports d'Iroh (voir `quic`) : le point QUIC et la découverte d'adresse
/// du relais. Ouverts si la box veut bien, sans faire échouer le reste.
fn extra_ports(n: &NetworkSettings) -> [(PortMappingProtocol, u16); 2] {
    [
        (PortMappingProtocol::UDP, n.listing_port),
        (
            PortMappingProtocol::UDP,
            n.listing_port
                .saturating_add(crate::quic::relay::QAD_OFFSET),
        ),
    ]
}

pub fn start(settings: Arc<RwLock<Settings>>, status: SharedStatus) {
    let _ = thread::Builder::new()
        .name("upnp".into())
        .spawn(move || run(settings, status));
}

fn run(settings: Arc<RwLock<Settings>>, status: SharedStatus) {
    // Ports réellement utilisés : ceux lus au démarrage du service.
    let network = settings
        .read()
        .map(|s| s.network.clone())
        .unwrap_or_default();
    let mut mapped: Option<Gateway> = None;
    let mut last = Instant::now() - RENEW_EVERY;
    loop {
        let wanted = settings.read().map(|s| s.network.upnp).unwrap_or(false);
        if !wanted {
            if let Some(gw) = mapped.take() {
                for (proto, port) in ports(&network).into_iter().chain(extra_ports(&network)) {
                    let _ = gw.remove_port(proto, port);
                }
            }
            set(&status, "desactive");
            last = Instant::now() - RENEW_EVERY;
        } else if mapped.is_none() || last.elapsed() >= RENEW_EVERY {
            if mapped.is_none() && direct() {
                // Adresse publique sur la carte réseau (VPS, serveur) : aucune
                // box à qui demander, les ports sont déjà joignables.
                set(&status, "direct");
                last = Instant::now();
                thread::sleep(CHECK_EVERY);
                continue;
            }
            if mapped.is_none() {
                set(&status, "recherche");
            }
            match open(&network) {
                Ok(gw) => {
                    mapped = Some(gw);
                    set(&status, "ouvert");
                }
                Err(e) => {
                    eprintln!("UPnP : {e}");
                    mapped = None;
                    set(&status, "echec");
                    if let Ok(mut s) = status.write() {
                        s.upnp_detail = e;
                    }
                }
            }
            last = Instant::now();
        }
        thread::sleep(CHECK_EVERY);
    }
}

fn open(network: &NetworkSettings) -> Result<Gateway, String> {
    let gw = find_gateway()?;
    let local = local_ip(gw.addr).ok_or("adresse locale introuvable")?;
    for (proto, port) in ports(network) {
        gw.add_port(
            proto,
            port,
            SocketAddr::new(local, port),
            LEASE_SECS,
            DESCRIPTION,
        )
        .map_err(|e| format!("la box refuse d'ouvrir le port {port} ({e})"))?;
    }
    for (proto, port) in extra_ports(network) {
        let _ = gw.add_port(
            proto,
            port,
            SocketAddr::new(local, port),
            LEASE_SECS,
            DESCRIPTION,
        );
    }
    Ok(gw)
}

/// Cherche la box : d'abord la recherche UPnP habituelle (multicast), puis
/// une demande adressée directement à la box. La réponse au multicast vient
/// d'une autre adresse que celle interrogée : un pare-feu local (ufw) la
/// prend pour une connexion entrante et la bloque, pas la réponse directe.
fn find_gateway() -> Result<Gateway, String> {
    let search = |target: SocketAddr| {
        igd_next::search_gateway(SearchOptions {
            broadcast_address: target,
            timeout: Some(Duration::from_secs(4)),
            ..Default::default()
        })
    };
    let multicast = match search(SearchOptions::default().broadcast_address) {
        Ok(gw) => return Ok(gw),
        Err(e) => e,
    };
    eprintln!("UPnP, recherche multicast : {multicast}");
    match default_gateway() {
        Some(ip) => search(SocketAddr::new(IpAddr::V4(ip), 1900)).map_err(|_| {
            format!(
                "la box ({ip}) ne répond pas en UPnP IGD : activez « UPnP IGD » dans son interface"
            )
        }),
        None => {
            Err("aucune box ne répond en UPnP IGD : activez « UPnP IGD » dans son interface".into())
        }
    }
}

/// Vrai si la machine porte elle-même une adresse publique (pas de NAT).
fn direct() -> bool {
    let probe = default_gateway()
        .map(IpAddr::V4)
        .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1)));
    local_ip(SocketAddr::new(probe, 1900)).is_some_and(veldra_core::network::is_public_ip)
}

/// Adresse de ce PC vue depuis la box (aucun paquet n'est envoyé).
fn local_ip(gateway: SocketAddr) -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect(gateway).ok()?;
    socket.local_addr().ok().map(|a| a.ip())
}

fn set(status: &SharedStatus, state: &str) {
    if let Ok(mut s) = status.write() {
        if s.upnp != state {
            s.upnp = state.into();
        }
        if state != "echec" {
            s.upnp_detail.clear();
        }
    }
}
