//! VPN port forwarding (Settings › VPN): NAT-PMP, RFC 6886.
//!
//! Behind a VPN, nobody can connect to the torrent engine, unless
//! the VPN opens a port for us. Proton VPN (and others) do it through
//! NAT-PMP: we ask the VPN gateway for a port (10.2.0.1 at
//! Proton), it answers with a number it chooses, valid 60 s, to be
//! renewed. This number changes at each VPN reconnection.
//!
//! - At service startup, before the torrent engine, a quick request
//!   (a few seconds at most) gives the port: the engine listens on it and
//!   announces it to the trackers and the DHT, instead of the settings port.
//! - Then, the request is renewed every 45 s. If the VPN gives a
//!   different port (reconnection), the service restarts right away to listen on it
//!   and announce it: the engine cannot change port while running. At
//!   most one restart every 10 minutes.
//! - All packets leave from the VPN address, bound to its card, and only
//!   go to its gateway (a private address).
//! - A VPN that does not answer (no NAT-PMP, option turned off at the
//!   provider) changes nothing: the engine keeps the settings port.

use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use veldra_core::network::NetworkSettings;
use veldra_core::settings::Settings;

const NATPMP_PORT: u16 = 5351;
/// Duration requested for each opening, as Proton VPN advises.
const LIFETIME_SECS: u32 = 60;
const RENEW_EVERY: Duration = Duration::from_secs(45);
/// Without an answer from the VPN, we retry less often.
const RETRY_EVERY: Duration = Duration::from_secs(120);
/// Between two service restarts for a new port, at least.
const RESTART_GAP_SECS: u64 = 600;
/// Successive waits for an answer (the RFC doubles starting at 250 ms).
const WAITS_MS: [u64; 4] = [250, 500, 1_000, 2_000];

/// Port the torrent engine listens on because the VPN opened it (0: none).
static IN_USE: AtomicU16 = AtomicU16::new(0);
static STATUS: Mutex<Option<Status>> = Mutex::new(None);

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct Status {
    /// "desactive", "sans_vpn", "recherche", "actif",
    /// "indisponible" or "a_appliquer" (new port, restart held back).
    pub state: &'static str,
    /// Last port given by the VPN.
    pub port: Option<u16>,
    /// Port the torrent engine listens on and announces.
    pub listening_port: u16,
    /// Public address of the VPN, if its gateway gives it.
    pub public_ip: Option<String>,
    pub gateway: Option<String>,
    /// Seconds since the last successful renewal.
    pub renewed_secs_ago: Option<u64>,
    /// Why it does not work, plainly.
    pub detail: String,
}

/// Listening port of the torrent engine: the one opened by the VPN, otherwise the one
/// from the settings.
pub fn torrent_port(network: &NetworkSettings) -> u16 {
    match IN_USE.load(Ordering::Relaxed) {
        0 => network.torrent_port,
        port => port,
    }
}

/// State for Settings › VPN.
pub fn status(network: &NetworkSettings) -> Status {
    let mut status = STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Status::new(initial_state(network)));
    status.listening_port = torrent_port(network);
    if let Some(at) = *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) {
        status.renewed_secs_ago = Some(at.elapsed().as_secs());
    }
    status
}

static RENEWED: Mutex<Option<Instant>> = Mutex::new(None);

impl Status {
    fn new(state: &'static str) -> Self {
        Self {
            state,
            port: None,
            listening_port: 0,
            public_ip: None,
            gateway: None,
            renewed_secs_ago: None,
            detail: String::new(),
        }
    }
}

fn initial_state(network: &NetworkSettings) -> &'static str {
    if !network.vpn_port_forward {
        "desactive"
    } else if super::bind_ip().is_none() || super::is_cut() {
        "sans_vpn"
    } else {
        "recherche"
    }
}

fn set(status: Status) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(status);
}

/// At service startup, after `vpn::init` and before the torrent engine:
/// asks the VPN for the port. Returns the port kept for the engine.
pub fn startup(network: &NetworkSettings) -> Option<u16> {
    let state = initial_state(network);
    if state != "recherche" {
        set(Status::new(state));
        return None;
    }
    let target = target(network)?;
    match ask(&target, None) {
        Ok(found) => {
            eprintln!("VPN: port {} opened by the VPN", found.port);
            IN_USE.store(found.port, Ordering::Relaxed);
            record(&target, &found, "actif");
            Some(found.port)
        }
        Err(e) => {
            eprintln!("VPN: no port opened by the VPN ({e})");
            failed(&target, e, None);
            None
        }
    }
}

/// Renews the opening and follows its changes (separate thread).
pub fn start(settings: Arc<RwLock<Settings>>) {
    let network = settings
        .read()
        .map(|s| s.network.clone())
        .unwrap_or_default();
    if initial_state(&network) != "recherche" {
        return;
    }
    let Some(target) = target(&network) else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("vpn-port".into())
        .spawn(move || {
            let mut last: Option<u16> = match IN_USE.load(Ordering::Relaxed) {
                0 => None,
                port => Some(port),
            };
            loop {
                std::thread::sleep(if last.is_some() {
                    RENEW_EVERY
                } else {
                    RETRY_EVERY
                });
                match ask(&target, last) {
                    Ok(found) => {
                        last = Some(found.port);
                        if found.port == IN_USE.load(Ordering::Relaxed) {
                            record(&target, &found, "actif");
                        } else if restart_allowed() {
                            eprintln!(
                                "VPN : nouveau port {} ouvert par le VPN, redémarrage du service",
                                found.port
                            );
                            record(&target, &found, "a_appliquer");
                            crate::update::restart_in_place();
                            return;
                        } else {
                            record(&target, &found, "a_appliquer");
                        }
                    }
                    Err(e) => {
                        eprintln!("VPN: port renewal impossible ({e})");
                        failed(&target, e, last);
                    }
                }
            }
        });
}

/// At most one restart for a new port every 10 minutes,
/// noted on disk to survive the restart itself.
fn restart_allowed() -> bool {
    let file = veldra_core::paths::data_dir().join("vpn-port-relance");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let before = std::fs::read_to_string(&file)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok());
    if before.is_some_and(|t| now.saturating_sub(t) < RESTART_GAP_SECS) {
        return false;
    }
    let _ = std::fs::write(&file, now.to_string());
    true
}

fn record(target: &Target, found: &Found, state: &'static str) {
    *RENEWED.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
    set(Status {
        state,
        port: Some(found.port),
        listening_port: 0,
        public_ip: found.public_ip.map(|ip| ip.to_string()),
        gateway: Some(target.gateway.to_string()),
        renewed_secs_ago: None,
        detail: String::new(),
    });
}

fn failed(target: &Target, detail: String, last: Option<u16>) {
    let previous = STATUS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .and_then(|s| s.public_ip);
    set(Status {
        state: "indisponible",
        port: last,
        listening_port: 0,
        public_ip: previous,
        gateway: Some(target.gateway.to_string()),
        renewed_secs_ago: None,
        detail,
    });
}

/// Where to send the requests: from the VPN address to its gateway.
struct Target {
    local: Ipv4Addr,
    gateway: Ipv4Addr,
}

fn target(network: &NetworkSettings) -> Option<Target> {
    let local = super::bind_ip().filter(|_| !super::is_cut())?;
    let gateway = network
        .vpn_gateway
        .parse()
        .ok()
        .unwrap_or_else(|| default_gateway(local));
    Some(Target { local, gateway })
}

/// First address of the VPN's /24: 10.2.0.2 → 10.2.0.1 (Proton VPN).
fn default_gateway(local: Ipv4Addr) -> Ipv4Addr {
    let [a, b, c, _] = local.octets();
    Ipv4Addr::new(a, b, c, 1)
}

#[derive(Debug, PartialEq, Eq)]
struct Found {
    port: u16,
    public_ip: Option<Ipv4Addr>,
}

/// Asks for the opening over UDP then TCP (the same port at Proton);
/// `wanted`: the port we already have, to keep if possible.
fn ask(target: &Target, wanted: Option<u16>) -> Result<Found, String> {
    let socket = UdpSocket::bind((target.local, 0))
        .map_err(|e| format!("adresse du VPN inutilisable ({e})"))?;
    super::bind_socket(socket2::SockRef::from(&socket), false)
        .map_err(|e| format!("carte du VPN inutilisable ({e})"))?;
    socket
        .connect(SocketAddr::from((target.gateway, NATPMP_PORT)))
        .map_err(|e| format!("passerelle {} injoignable ({e})", target.gateway))?;
    ask_on(&socket, wanted)
}

/// The three requests, on a socket already bound to the gateway.
fn ask_on(socket: &UdpSocket, wanted: Option<u16>) -> Result<Found, String> {
    let port = wanted.unwrap_or(0);
    let udp = exchange(socket, &mapping_request(1, port.max(1), port))?;
    let udp = parse_mapping(&udp, 1)?;
    // The TCP follows the port obtained over UDP.
    let tcp = exchange(socket, &mapping_request(2, udp, udp))?;
    let tcp = parse_mapping(&tcp, 2)?;
    if tcp != udp {
        eprintln!("VPN: different UDP ({udp}) and TCP ({tcp}) ports, TCP kept");
    }
    let public_ip = exchange(socket, &[0, 0])
        .ok()
        .and_then(|r| parse_address(&r).ok());
    Ok(Found {
        port: tcp,
        public_ip,
    })
}

/// Sends `request` and waits for the answer, retrying (RFC 6886 § 3.1).
fn exchange(socket: &UdpSocket, request: &[u8]) -> Result<Vec<u8>, String> {
    let mut buf = [0u8; 64];
    for wait in WAITS_MS {
        socket
            .send(request)
            .map_err(|e| format!("envoi impossible ({e})"))?;
        let _ = socket.set_read_timeout(Some(Duration::from_millis(wait)));
        let until = Instant::now() + Duration::from_millis(wait);
        while Instant::now() < until {
            match socket.recv(&mut buf) {
                // A reply to that request (same operation code).
                Ok(n) if n >= 2 && buf[1] == 128 + request[1] => return Ok(buf[..n].to_vec()),
                Ok(_) => continue,
                Err(_) => break,
            }
        }
    }
    Err("le VPN ne répond pas en NAT-PMP : activez la redirection de port chez votre fournisseur (Proton VPN : « Redirection de port », serveur P2P)".into())
}

/// Opening request: opcode 1 (UDP) or 2 (TCP).
fn mapping_request(opcode: u8, internal: u16, external: u16) -> [u8; 12] {
    let mut r = [0u8; 12];
    r[1] = opcode;
    r[4..6].copy_from_slice(&internal.to_be_bytes());
    r[6..8].copy_from_slice(&external.to_be_bytes());
    r[8..12].copy_from_slice(&LIFETIME_SECS.to_be_bytes());
    r
}

fn result_code(r: &[u8]) -> Result<(), String> {
    if r.first() != Some(&0) {
        return Err("réponse NAT-PMP d'une version inconnue".into());
    }
    match u16::from_be_bytes([r[2], r[3]]) {
        0 => Ok(()),
        2 => Err("le VPN refuse d'ouvrir un port (redirection de port désactivée ?)".into()),
        3 => Err("le VPN n'est pas encore connecté".into()),
        4 => Err("le VPN n'a plus de port libre".into()),
        code => Err(format!("le VPN refuse (code NAT-PMP {code})")),
    }
}

fn parse_mapping(r: &[u8], opcode: u8) -> Result<u16, String> {
    if r.len() < 16 || r[1] != 128 + opcode {
        return Err("réponse NAT-PMP invalide".into());
    }
    result_code(r)?;
    let port = u16::from_be_bytes([r[10], r[11]]);
    let lifetime = u32::from_be_bytes([r[12], r[13], r[14], r[15]]);
    if port < 1024 || lifetime == 0 {
        return Err(format!("port {port} inutilisable donné par le VPN"));
    }
    Ok(port)
}

fn parse_address(r: &[u8]) -> Result<Ipv4Addr, String> {
    if r.len() < 12 || r[1] != 128 {
        return Err("réponse NAT-PMP invalide".into());
    }
    result_code(r)?;
    Ok(Ipv4Addr::new(r[8], r[9], r[10], r[11]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapping_reply(opcode: u8, code: u16, port: u16, lifetime: u32) -> Vec<u8> {
        let mut r = vec![0, 128 + opcode];
        r.extend(code.to_be_bytes());
        r.extend(1234u32.to_be_bytes());
        r.extend(1u16.to_be_bytes());
        r.extend(port.to_be_bytes());
        r.extend(lifetime.to_be_bytes());
        r
    }

    #[test]
    fn rfc_compliant_request() {
        assert_eq!(
            mapping_request(2, 51_234, 51_234),
            [0, 2, 0, 0, 0xc8, 0x22, 0xc8, 0x22, 0, 0, 0, 60]
        );
    }

    #[test]
    fn lit_le_port_donne() {
        assert_eq!(
            parse_mapping(&mapping_reply(1, 0, 51_234, 60), 1),
            Ok(51_234)
        );
        assert!(parse_mapping(&mapping_reply(1, 2, 51_234, 60), 1).is_err());
        assert!(parse_mapping(&mapping_reply(1, 0, 80, 60), 1).is_err());
        assert!(parse_mapping(&mapping_reply(1, 0, 51_234, 0), 1).is_err());
        assert!(parse_mapping(&mapping_reply(2, 0, 51_234, 60), 1).is_err());
        assert!(parse_mapping(&[0, 129, 0], 1).is_err());
    }

    #[test]
    fn reads_the_public_address() {
        let r = [0, 128, 0, 0, 0, 0, 0, 1, 185, 159, 157, 7];
        assert_eq!(parse_address(&r), Ok(Ipv4Addr::new(185, 159, 157, 7)));
    }

    #[test]
    fn reads_default_gateway() {
        assert_eq!(
            default_gateway(Ipv4Addr::new(10, 2, 0, 2)),
            Ipv4Addr::new(10, 2, 0, 1)
        );
    }

    /// NAT-PMP fake gateway that changes port, like Proton VPN on
    /// a reconnection.
    #[test]
    fn follows_the_gateway_port() {
        let gateway = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = gateway.local_addr().unwrap().port();
        let given = Arc::new(AtomicU16::new(51_234));
        let g = given.clone();
        std::thread::spawn(move || {
            let mut buf = [0u8; 64];
            while let Ok((n, from)) = gateway.recv_from(&mut buf) {
                let reply = match buf[1] {
                    0 => vec![0, 128, 0, 0, 0, 0, 0, 1, 185, 159, 157, 7],
                    op if n == 12 => mapping_reply(op, 0, g.load(Ordering::Relaxed), 60),
                    _ => continue,
                };
                let _ = gateway.send_to(&reply, from);
            }
        });
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(("127.0.0.1", port)).unwrap();
        let ask_here = |wanted: Option<u16>| ask_on(&socket, wanted).unwrap();
        let first = ask_here(None);
        assert_eq!(first.port, 51_234);
        assert_eq!(first.public_ip, Some(Ipv4Addr::new(185, 159, 157, 7)));
        given.store(60_001, Ordering::Relaxed);
        assert_eq!(ask_here(Some(51_234)).port, 60_001);
    }

    #[test]
    fn no_response_clear_message() {
        let mute = UdpSocket::bind("127.0.0.1:0").unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.connect(mute.local_addr().unwrap()).unwrap();
        let e = exchange(&socket, &mapping_request(1, 1, 0)).unwrap_err();
        assert!(e.contains("Redirection de port"), "{e}");
    }
}
