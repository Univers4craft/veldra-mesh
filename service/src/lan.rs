//! Discovery of the other Veldra instances on the local network (same router).
//!
//! Two PCs in the same home reach the Internet with the same public
//! address: at the DHT rendezvous, the other one looks like this PC itself, and
//! most routers cannot route back inside a connection
//! addressed to their own public address. Each service therefore also shouts,
//! on the local network only (UDP broadcast), the port of its listing
//! server. The services heard are added to the peer list.
//!
//! Only private addresses (192.168.x.x, 10.x.x.x...) are kept, and
//! a peer that stays silent for more than a few minutes is forgotten.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::peers::PeerList;

/// UDP port of the local broadcast.
pub const LAN_PORT: u16 = 47_815;
const PREFIX: &str = "veldra-lan:v1:";
const SHOUT_EVERY: Duration = Duration::from_secs(30);
const FORGET_AFTER: Duration = Duration::from_secs(150);
/// Veldra instances kept at most on the local network. A home has a few;
/// without a limit, a device on the network could fill the peer list with
/// fake announcements and cut this PC off from the real peers.
const MAX_LAN_PEERS: usize = 8;

fn heard_ips() -> &'static Mutex<HashSet<Ipv4Addr>> {
    static IPS: OnceLock<Mutex<HashSet<Ipv4Addr>>> = OnceLock::new();
    IPS.get_or_init(Mutex::default)
}

/// True if this private address is that of a Veldra heard on the local
/// network: only those can be called, never the rest of the network.
pub fn is_lan_peer(ip: Ipv4Addr) -> bool {
    heard_ips().lock().is_ok_and(|s| s.contains(&ip))
}

/// Starts the broadcast and the listening in their own thread. Without the port
/// (already taken, no network), the service continues without local discovery.
pub fn start(found: PeerList, listing_port: u16) {
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_PORT)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("local network: port {LAN_PORT} unavailable ({e})");
            return;
        }
    };
    if socket.set_broadcast(true).is_err()
        || socket
            .set_read_timeout(Some(Duration::from_secs(1)))
            .is_err()
    {
        return;
    }
    let me = instance_id();
    let _ = thread::Builder::new()
        .name("reseau-local".into())
        .spawn(move || run(&socket, &found, &me, listing_port));
}

fn run(socket: &UdpSocket, found: &PeerList, me: &str, listing_port: u16) {
    let shout = format!("{PREFIX}{me}:{listing_port}");
    let mut heard: HashMap<SocketAddrV4, Instant> = HashMap::new();
    let mut next_shout = Instant::now();
    let mut buf = [0u8; 128];
    loop {
        if Instant::now() >= next_shout {
            let _ = socket.send_to(shout.as_bytes(), (Ipv4Addr::BROADCAST, LAN_PORT));
            next_shout = Instant::now() + SHOUT_EVERY;
        }
        if let Ok((n, std::net::SocketAddr::V4(from))) = socket.recv_from(&mut buf) {
            if let Some(peer) = parse(&buf[..n], *from.ip(), me) {
                hear(&mut heard, peer, Instant::now());
            }
        }
        heard.retain(|_, at| at.elapsed() < FORGET_AFTER);
        if let Ok(mut ips) = heard_ips().lock() {
            *ips = heard.keys().map(|p| *p.ip()).collect();
        }
        merge(found, &heard);
    }
}

/// Reads a received shout: the peer (sending address, announced port), unless it is
/// this service itself or an address that is not on the local network.
fn parse(packet: &[u8], from: Ipv4Addr, me: &str) -> Option<SocketAddrV4> {
    let text = std::str::from_utf8(packet).ok()?.strip_prefix(PREFIX)?;
    let (id, port) = text.split_once(':')?;
    let port: u16 = port.parse().ok()?;
    let local = from.is_private() && !from.is_loopback();
    (id != me && local && port >= 1024).then(|| SocketAddrV4::new(from, port))
}

/// Remembers a heard peer. An address counts only once (its latest
/// announced port), and the list is bounded: a newcomer gets in only if
/// there is room left, those already known are always refreshed.
fn hear(heard: &mut HashMap<SocketAddrV4, Instant>, peer: SocketAddrV4, at: Instant) {
    heard.retain(|p, _| p.ip() != peer.ip() || *p == peer);
    if heard.contains_key(&peer) || heard.len() < MAX_LAN_PEERS {
        heard.insert(peer, at);
    }
}

/// Puts the local peers in the shared list, next to those from the DHT
/// (which are all public), and removes those that went silent.
fn merge(found: &PeerList, heard: &HashMap<SocketAddrV4, Instant>) {
    let Ok(mut list) = found.write() else {
        return;
    };
    list.retain(|p| !p.ip().is_private() || (heard.contains_key(p) && !crate::quic::covered(*p)));
    for peer in heard.keys() {
        if !list.contains(peer) && !crate::quic::covered(*peer) {
            list.push(*peer);
        }
    }
}

/// Id of this launch, to recognize its own shouts.
fn instance_id() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let seed = format!("{nanos}:{}", std::process::id());
    sha1_smol::Sha1::from(seed).digest().to_string()[..16].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_local_network_shout() {
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        let peer = parse(b"veldra-lan:v1:abc:47812", ip, "moi");
        assert_eq!(peer, Some(SocketAddrV4::new(ip, 47812)));
        // Its own shout, a public address, a reserved port: ignored.
        assert_eq!(parse(b"veldra-lan:v1:moi:47812", ip, "moi"), None);
        assert_eq!(
            parse(b"veldra-lan:v1:abc:47812", Ipv4Addr::new(8, 8, 8, 8), "moi"),
            None
        );
        assert_eq!(parse(b"veldra-lan:v1:abc:80", ip, "moi"), None);
        assert_eq!(parse(b"autre chose", ip, "moi"), None);
    }

    #[test]
    fn network_device_does_not_fill_the_list() {
        let mut heard = HashMap::new();
        let now = Instant::now();
        let ip = Ipv4Addr::new(192, 168, 1, 66);
        // A thousand ports announced by the same machine: a single slot.
        for port in 1024..2024 {
            hear(&mut heard, SocketAddrV4::new(ip, port), now);
        }
        assert_eq!(heard.len(), 1);
        assert!(heard.contains_key(&SocketAddrV4::new(ip, 2023)));
        // Many (spoofed) addresses: bounded.
        for last in 1..=200u8 {
            hear(
                &mut heard,
                SocketAddrV4::new(Ipv4Addr::new(10, 0, 0, last), 47812),
                now,
            );
        }
        assert_eq!(heard.len(), MAX_LAN_PEERS);
        // A peer already known is refreshed even when the list is full.
        let later = now + Duration::from_secs(60);
        hear(&mut heard, SocketAddrV4::new(ip, 2023), later);
        assert_eq!(heard[&SocketAddrV4::new(ip, 2023)], later);
    }

    #[test]
    fn keeps_the_dht_peers() {
        let found = PeerList::default();
        let public = SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 47812);
        let local = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 47812);
        found.write().unwrap().push(public);
        let mut heard = HashMap::from([(local, Instant::now())]);
        merge(&found, &heard);
        assert_eq!(*found.read().unwrap(), [public, local]);
        heard.clear();
        merge(&found, &heard);
        assert_eq!(*found.read().unwrap(), [public]);
    }
}
