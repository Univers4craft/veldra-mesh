//! VPN (Réglages › VPN) : tout le trafic du service passe par la carte
//! réseau du VPN choisie, sinon rien ne passe.
//!
//! - VPN présent : tout part de l'adresse du VPN et, sous Linux et macOS,
//!   est aussi lié à sa carte : moteur torrent (DHT, trackers, pairs), nœud
//!   DHT de Veldra, Iroh et appels web. Sans cette liaison, un VPN qui ne
//!   prend pas la route par défaut (tunnel partiel) laisserait sortir par la
//!   connexion normale des paquets à l'adresse du VPN, que la box peut
//!   traduire avec l'IP réelle. Windows n'envoie un paquet que par la carte
//!   de son adresse source ; le moteur torrent y est lié à la carte aussi.
//! - VPN choisi mais absent : coupure. Les appels web partent d'une adresse
//!   qui n'existe pas (ils échouent), le DHT reste sur ce PC et les torrents
//!   ne joignent plus personne.
//! - Toutes les 5 s, le service vérifie la carte ; si elle apparaît,
//!   disparaît ou change d'adresse, il redémarre pour tout rebrancher.

use std::net::Ipv4Addr;
use std::sync::OnceLock;
use std::time::Duration;

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};

pub mod wireguard;
#[cfg(not(windows))]
mod wireguard_nm;
#[cfg(windows)]
mod wireguard_windows;
#[cfg_attr(not(windows), allow(dead_code))]
mod wireguard_windows_scripts;
use serde::Serialize;

/// Adresse réservée à la documentation (RFC 5737) : jamais attribuée, donc
/// toute connexion qui en part échoue.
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
    /// Le nom ressemble à celui d'un VPN (WireGuard, OpenVPN, Proton…).
    pub vpn: bool,
}

#[derive(Debug, Serialize)]
pub struct Report {
    /// « aucun », « actif » ou « coupe ».
    pub state: &'static str,
    pub interface: String,
    /// Une carte de VPN existe sur ce PC, même non choisie.
    pub detected: bool,
    pub cards: Vec<Card>,
    /// Tunnels WireGuard importés dans Veldra.
    pub tunnels: Vec<wireguard::Tunnel>,
    /// L'import d'un fichier WireGuard est possible sur ce système.
    pub wireguard: bool,
    /// Windows sans WireGuard pour Windows : l'interface propose la page
    /// officielle de téléchargement.
    pub wireguard_missing: bool,
}

/// Lit le réglage au démarrage du service et lance la surveillance.
pub fn init(interface: &str) {
    let mut state = resolve(interface);
    // Tunnel importé dans Veldra et pas encore levé : le service le lève.
    if matches!(state, State::Cut { .. }) && raise(interface) {
        state = resolve(interface);
    }
    match &state {
        State::On { name, .. } => eprintln!("VPN : trafic par « {name} »"),
        State::Cut { name } => eprintln!("VPN : « {name} » absent, trafic coupé"),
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
                eprintln!("VPN : la carte a changé, redémarrage du service");
                crate::update::restart_in_place();
                return;
            }
        });
}

/// Lève un tunnel de Veldra, au plus une fois toutes les 30 s ; `true`
/// s'il vient d'être levé.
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
            // Le temps que la carte reçoive son adresse.
            std::thread::sleep(Duration::from_secs(2));
            true
        }
        Err(e) => {
            eprintln!("VPN : tunnel « {interface} » pas levé ({e})");
            false
        }
    }
}

fn state() -> &'static State {
    STATE.get().unwrap_or(&State::Off)
}

/// Adresse dont partent les connexions : celle du VPN, `BLOCKED` s'il est
/// coupé, `None` sans VPN.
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

/// Nom de la carte du VPN quand il est actif.
pub fn device() -> Option<String> {
    device_of(state())
}

fn device_of(state: &State) -> Option<String> {
    match state {
        State::On { name, .. } => Some(name.clone()),
        State::Off | State::Cut { .. } => None,
    }
}

/// Client web qui respecte le VPN : à utiliser pour tout appel sortant.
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

/// Lie `socket` à la carte du VPN quand il est actif (rien sinon) : ses
/// paquets ne peuvent plus sortir par une autre carte, même si la table de
/// routage les y enverrait. Linux : SO_BINDTODEVICE ; macOS : IP_BOUND_IF.
/// Windows : rien à faire, l'adresse du VPN suffit (voir en tête).
pub fn bind_socket(socket: socket2::SockRef<'_>) -> std::io::Result<()> {
    match device() {
        Some(name) => bind_socket_to(socket, &name),
        None => Ok(()),
    }
}

/// Pour le nœud DHT de Veldra (`mainline`), appelé avant tout envoi.
pub fn dht_socket_hook(socket: &std::net::UdpSocket) -> std::io::Result<()> {
    bind_socket(socket2::SockRef::from(socket))
}

#[cfg(target_os = "linux")]
fn bind_socket_to(socket: socket2::SockRef<'_>, name: &str) -> std::io::Result<()> {
    socket.bind_device(Some(name.as_bytes()))
}

#[cfg(target_os = "macos")]
fn bind_socket_to(socket: socket2::SockRef<'_>, name: &str) -> std::io::Result<()> {
    let cname = std::ffi::CString::new(name).map_err(std::io::Error::other)?;
    let index = std::num::NonZeroU32::new(unsafe { libc::if_nametoindex(cname.as_ptr()) })
        .ok_or_else(std::io::Error::last_os_error)?;
    match socket.local_addr()?.as_socket() {
        Some(std::net::SocketAddr::V6(_)) => socket.bind_device_by_index_v6(Some(index)),
        _ => socket.bind_device_by_index_v4(Some(index)),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn bind_socket_to(_socket: socket2::SockRef<'_>, _name: &str) -> std::io::Result<()> {
    Ok(())
}

/// Lie à la carte du VPN les sockets UDP de ce processus déjà ouverts sur
/// `local` (ceux qu'Iroh crée lui-même, sans réglage pour la carte). À
/// appeler avant le premier envoi. Renvoie le nombre de sockets liés.
#[cfg(unix)]
pub fn bind_open_udp_sockets(local: std::net::SocketAddr) -> std::io::Result<usize> {
    use std::os::fd::BorrowedFd;
    if device().is_none() {
        return Ok(0);
    }
    let mut bound = 0;
    for fd in open_fds() {
        // Seulement un descripteur ouvert ; rien d'autre ne ferme de socket
        // pendant l'appel (démarrage d'Iroh), et on n'en ferme aucun.
        if unsafe { libc::fcntl(fd, libc::F_GETFD) } == -1 {
            continue;
        }
        let fd = unsafe { BorrowedFd::borrow_raw(fd) };
        let socket = socket2::SockRef::from(&fd);
        let udp_here = socket.r#type().is_ok_and(|t| t == socket2::Type::DGRAM)
            && socket
                .local_addr()
                .ok()
                .and_then(|a| a.as_socket())
                .is_some_and(|a| a == local);
        if udp_here {
            bind_socket(socket)?;
            bound += 1;
        }
    }
    Ok(bound)
}

#[cfg(not(unix))]
pub fn bind_open_udp_sockets(_local: std::net::SocketAddr) -> std::io::Result<usize> {
    Ok(0)
}

#[cfg(unix)]
fn open_fds() -> Vec<std::os::fd::RawFd> {
    #[cfg(target_os = "linux")]
    if let Ok(dir) = std::fs::read_dir("/proc/self/fd") {
        return dir
            .flatten()
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .collect();
    }
    // macOS (ou /proc absent) : les numéros possibles, un par un.
    let max = unsafe { libc::getdtablesize() }.clamp(0, 65_536);
    (0..max).collect()
}

pub fn report(configured: &str) -> Report {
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

/// Cartes réseau de ce PC (hors boucle locale), avec leur adresse IPv4.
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
    fn carte_du_moteur_seulement_quand_le_vpn_est_actif() {
        let on = State::On {
            name: "wg0".into(),
            ip: Ipv4Addr::new(10, 2, 0, 2),
        };
        assert_eq!(device_of(&on).as_deref(), Some("wg0"));
        assert_eq!(device_of(&State::Off), None);
        assert_eq!(device_of(&State::Cut { name: "wg0".into() }), None);
    }

    #[test]
    fn reconnait_les_cartes_de_vpn() {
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
    fn carte_absente_coupe() {
        assert_eq!(resolve(""), State::Off);
        assert_eq!(
            resolve("carte-qui-n-existe-pas"),
            State::Cut {
                name: "carte-qui-n-existe-pas".into()
            }
        );
    }
}
