//! VPN (Settings › VPN): all the service's traffic goes through the chosen
//! VPN network card, otherwise nothing goes through.
//!
//! - VPN present: everything leaves from the VPN address and, on Linux and macOS,
//!   is also bound to its card: torrent engine (DHT, trackers, peers), Veldra
//!   DHT node, Iroh and web calls. Without this binding, a VPN that does not
//!   take the default route (partial tunnel) would let packets to the VPN address
//!   leave through the normal connection, which the router may
//!   translate to the real IP. Windows only sends a packet through the card
//!   of its source address; the torrent engine is also bound to the card there.
//! - VPN chosen but absent: cut-off. Web calls leave from an address
//!   that does not exist (they fail), the DHT stays on this PC and torrents
//!   no longer reach anyone.
//! - Every 5 s, the service checks the card; if it appears,
//!   disappears or changes address, it restarts to reconnect everything.

use std::net::Ipv4Addr;
use std::sync::OnceLock;
use std::time::Duration;

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};

pub mod natpmp;
pub mod wireguard;
#[cfg(not(windows))]
mod wireguard_nm;
#[cfg(windows)]
mod wireguard_windows;
#[cfg_attr(not(windows), allow(dead_code))]
mod wireguard_windows_scripts;
use serde::Serialize;

/// Address reserved for documentation (RFC 5737): never assigned, so
/// any connection leaving from it fails.
pub const BLOCKED: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
const CHECK_EVERY: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Off,
    On { name: String, ip: Ipv4Addr },
    Cut { name: String },
}

static STATE: OnceLock<State> = OnceLock::new();

#[derive(Debug, Serialize)]
pub struct Card {
    pub name: String,
    /// The name looks like that of a VPN (WireGuard, OpenVPN, Proton…).
    pub vpn: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// "aucun", "actif" or "coupe".
    pub state: &'static str,
    pub interface: String,
    /// A VPN card exists on this PC, even if not chosen.
    pub detected: bool,
    pub cards: Vec<Card>,
    /// WireGuard tunnels imported into Veldra.
    pub tunnels: Vec<wireguard::Tunnel>,
    /// Importing a WireGuard file is possible on this system.
    pub wireguard: bool,
    /// Windows without WireGuard for Windows: the interface offers the official
    /// download page.
    pub wireguard_missing: bool,
    /// Port forwarding requested from the VPN (NAT-PMP).
    pub port_forward: natpmp::Status,
    pub port_forward_enabled: bool,
    pub gateway_setting: String,
}

/// Reads the setting at service startup and starts the monitoring.
pub fn init(interface: &str) {
    let mut state = resolve(interface);
    // Tunnel imported into Veldra and not yet brought up: the service brings it up.
    if matches!(state, State::Cut { .. }) && raise(interface) {
        state = resolve(interface);
    }
    match &state {
        State::On { name, .. } => eprintln!("VPN: traffic through \"{name}\""),
        State::Cut { name } => eprintln!("VPN: \"{name}\" absent, traffic cut"),
        State::Off => {}
    }
    let _ = STATE.set(state.clone());
    if state == State::Off {
        return;
    }
    let interface = interface.to_owned();
    let _ = std::thread::Builder::new()
        .name("vpn".into())
        .spawn(move || loop {
            std::thread::sleep(CHECK_EVERY);
            if matches!(state, State::Cut { .. }) {
                raise(&interface);
            }
            if resolve(&interface) != state {
                eprintln!("VPN: the card changed, restarting the service");
                crate::update::restart_in_place();
                return;
            }
        });
}

/// Brings up a Veldra tunnel, at most once every 30 s; `true`
/// if it has just been brought up.
fn raise(interface: &str) -> bool {
    use std::sync::Mutex;
    use std::time::Instant;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    if !interface.starts_with(wireguard::PREFIX) {
        return false;
    }
    {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        if last.is_some_and(|at| at.elapsed() < Duration::from_secs(30)) {
            return false;
        }
        *last = Some(Instant::now());
    }
    match wireguard::up(interface) {
        Ok(()) => {
            // The time for the card to receive its address.
            std::thread::sleep(Duration::from_secs(2));
            true
        }
        Err(e) => {
            eprintln!("VPN: tunnel \"{interface}\" not brought up ({e})");
            false
        }
    }
}

fn state() -> &'static State {
    STATE.get().unwrap_or(&State::Off)
}

/// Address connections leave from: the VPN's, `BLOCKED` if it is
/// cut, `None` without a VPN.
pub fn bind_ip() -> Option<Ipv4Addr> {
    match state() {
        State::Off => None,
        State::On { ip, .. } => Some(*ip),
        State::Cut { .. } => Some(BLOCKED),
    }
}

pub fn is_cut() -> bool {
    matches!(state(), State::Cut { .. })
}

/// Name of the VPN card when it is active.
pub fn device() -> Option<String> {
    device_of(state())
}

fn device_of(state: &State) -> Option<String> {
    match state {
        State::On { name, .. } => Some(name.clone()),
        State::Off | State::Cut { .. } => None,
    }
}

/// Web client that respects the VPN: to be used for every outgoing call.
pub fn client() -> reqwest::ClientBuilder {
    let builder = reqwest::Client::builder();
    let builder = match bind_ip() {
        Some(ip) => builder.local_address(std::net::IpAddr::V4(ip)),
        None => builder,
    };
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    let builder = match device() {
        Some(name) => builder.interface(&name),
        None => builder,
    };
    builder
}

/// Binds `socket` to the VPN card when it is active (nothing otherwise): its
/// packets can no longer leave through another card, even if the
/// routing table would send them there. Linux: SO_BINDTODEVICE; macOS: IP_BOUND_IF.
/// Windows: nothing to do, the VPN address is enough (see the top).
pub fn bind_socket(socket: socket2::SockRef<'_>, v6: bool) -> std::io::Result<()> {
    match device() {
        Some(name) => bind_socket_to(socket, &name, v6),
        None => Ok(()),
    }
}

/// For the Veldra DHT node (`mainline`, IPv4), called before any send.
pub fn dht_socket_hook(socket: &std::net::UdpSocket) -> std::io::Result<()> {
    bind_socket(socket2::SockRef::from(socket), false)
}

/// For Iroh: every UDP socket it creates (`netwatch`), including those it
/// recreates after a network change, is bound to the VPN card before
/// being opened. An error makes its creation fail: nothing leaves.
pub fn install_iroh_socket_hook() {
    netwatch::set_default_configure(|socket, family| {
        bind_socket(
            socket2::SockRef::from(&socket),
            family == netwatch::IpFamily::V6,
        )
    });
}

#[cfg(target_os = "linux")]
fn bind_socket_to(socket: socket2::SockRef<'_>, name: &str, _v6: bool) -> std::io::Result<()> {
    socket.bind_device(Some(name.as_bytes()))
}

#[cfg(target_os = "macos")]
fn bind_socket_to(socket: socket2::SockRef<'_>, name: &str, v6: bool) -> std::io::Result<()> {
    let cname = std::ffi::CString::new(name).map_err(std::io::Error::other)?;
    let index = std::num::NonZeroU32::new(unsafe { libc::if_nametoindex(cname.as_ptr()) })
        .ok_or_else(std::io::Error::last_os_error)?;
    if v6 {
        socket.bind_device_by_index_v6(Some(index))
    } else {
        socket.bind_device_by_index_v4(Some(index))
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn bind_socket_to(_socket: socket2::SockRef<'_>, _name: &str, _v6: bool) -> std::io::Result<()> {
    Ok(())
}

pub fn report(network: &veldra_core::network::NetworkSettings) -> Report {
    let configured = network.vpn_interface.as_str();
    #[cfg(windows)]
    let wireguard = wireguard_windows::installed();
    #[cfg(not(windows))]
    let wireguard = cfg!(target_os = "linux");
    let cards: Vec<Card> = cards()
        .into_iter()
        .map(|(name, _)| Card {
            vpn: looks_like_vpn(&name),
            name,
        })
        .collect();
    Report {
        state: match state() {
            State::Off => "aucun",
            State::On { .. } => "actif",
            State::Cut { .. } => "coupe",
        },
        interface: configured.to_owned(),
        detected: cards.iter().any(|c| c.vpn),
        cards,
        tunnels: wireguard::list(),
        wireguard,
        wireguard_missing: cfg!(windows) && !wireguard,
        port_forward: natpmp::status(network),
        port_forward_enabled: network.vpn_port_forward,
        gateway_setting: network.vpn_gateway.clone(),
    }
}

fn resolve(interface: &str) -> State {
    let interface = interface.trim();
    if interface.is_empty() {
        return State::Off;
    }
    match cards().into_iter().find(|(name, _)| name == interface) {
        Some((name, Some(ip))) => State::On { name, ip },
        _ => State::Cut {
            name: interface.to_owned(),
        },
    }
}

/// Network cards of this PC (excluding loopback), with their IPv4 address.
fn cards() -> Vec<(String, Option<Ipv4Addr>)> {
    let mut list: Vec<(String, Option<Ipv4Addr>)> = Vec::new();
    for card in NetworkInterface::show().unwrap_or_default() {
        if card.internal {
            continue;
        }
        let ip = card.addr.iter().find_map(|a| match a {
            Addr::V4(v4) if !v4.ip.is_loopback() && !v4.ip.is_link_local() => Some(v4.ip),
            _ => None,
        });
        match list.iter_mut().find(|(n, _)| *n == card.name) {
            Some(entry) => entry.1 = entry.1.or(ip),
            None => list.push((card.name, ip)),
        }
    }
    list.sort_by(|a, b| {
        looks_like_vpn(&b.0)
            .cmp(&looks_like_vpn(&a.0))
            .then(a.0.cmp(&b.0))
    });
    list
}

fn looks_like_vpn(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "tun", "tap", "wg", "ppp", "utun", "ipsec", "proton", "nordlynx", "mullvad", "pia",
    ]
    .iter()
    .any(|p| n.starts_with(p))
        || ["wireguard", "openvpn", "vpn", "wintun", "tap-windows"]
            .iter()
            .any(|w| n.contains(w))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engine_adapter_only_when_vpn_is_active() {
        let on = State::On {
            name: "wg0".into(),
            ip: Ipv4Addr::new(10, 2, 0, 2),
        };
        assert_eq!(device_of(&on).as_deref(), Some("wg0"));
        assert_eq!(device_of(&State::Off), None);
        assert_eq!(device_of(&State::Cut { name: "wg0".into() }), None);
    }

    #[test]
    fn recognizes_vpn_adapters() {
        for name in [
            "wg0",
            "tun0",
            "proton0",
            "nordlynx",
            "ProtonVPN",
            "Mullvad",
            "OpenVPN TAP-Windows6",
        ] {
            assert!(looks_like_vpn(name), "{name}");
        }
        for name in [
            "eth0",
            "wlan0",
            "enp3s0",
            "Wi-Fi",
            "Ethernet",
            "docker0",
            "tailscale0",
        ] {
            assert!(!looks_like_vpn(name), "{name}");
        }
    }

    #[test]
    fn missing_adapter_cuts() {
        assert_eq!(resolve(""), State::Off);
        assert_eq!(
            resolve("carte-qui-n-existe-pas"),
            State::Cut {
                name: "carte-qui-n-existe-pas".into()
            }
        );
    }
}
