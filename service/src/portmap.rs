//! Automatic port opening by the router (UPnP), if the user
//! chose it in Settings > Network. Openings last an hour and are
//! renewed every 20 minutes; turning the option off removes them.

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

/// The ports to open: protocol, number.
fn ports(n: &NetworkSettings) -> [(PortMappingProtocol, u16); 3] {
    [
        (PortMappingProtocol::TCP, n.torrent_port),
        (PortMappingProtocol::TCP, n.listing_port),
        (PortMappingProtocol::UDP, n.dht_port),
    ]
}

/// Iroh ports (see `quic`): the QUIC endpoint and the relay's address
/// discovery. Opened if the router agrees, without making the rest fail.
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
    // Ports actually used: those read at service startup.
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
                // Public address on the network card (VPS, server): no
                // router to ask, the ports are already reachable.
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

/// Looks for the router: first the usual UPnP search (multicast), then
/// a request addressed directly to the router. The multicast response comes
/// from another address than the one queried: a local firewall (ufw)
/// takes it for an incoming connection and blocks it, unlike the direct response.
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

/// True if the machine itself carries a public address (no NAT).
fn direct() -> bool {
    let probe = default_gateway()
        .map(IpAddr::V4)
        .unwrap_or(IpAddr::V4(std::net::Ipv4Addr::new(192, 0, 2, 1)));
    local_ip(SocketAddr::new(probe, 1900)).is_some_and(veldra_core::network::is_public_ip)
}

/// Address of this PC as seen from the router (no packet is sent).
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
