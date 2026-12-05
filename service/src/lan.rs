//! Découverte des autres Veldra du réseau local (même box).
//!
//! Deux PC de la même maison sortent sur Internet avec la même adresse
//! publique : au rendez-vous DHT, l'autre passe pour ce PC lui-même, et la
//! plupart des box ne savent pas renvoyer vers l'intérieur une connexion
//! adressée à leur propre adresse publique. Chaque service crie donc aussi,
//! sur le réseau local seulement (diffusion UDP), le port de son serveur de
//! fiches. Les services entendus sont ajoutés à la liste des pairs.
//!
//! Seules des adresses privées (192.168.x.x, 10.x.x.x…) sont retenues, et
//! un pair qui se tait plus de quelques minutes est oublié.

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use crate::peers::PeerList;

/// Port UDP de la diffusion locale.
pub const LAN_PORT: u16 = 47_815;
const PREFIX: &str = "veldra-lan:v1:";
const SHOUT_EVERY: Duration = Duration::from_secs(30);
const FORGET_AFTER: Duration = Duration::from_secs(150);

fn heard_ips() -> &'static Mutex<HashSet<Ipv4Addr>> {
    static IPS: OnceLock<Mutex<HashSet<Ipv4Addr>>> = OnceLock::new();
    IPS.get_or_init(Mutex::default)
}

/// Vrai si cette adresse privée est celle d'un Veldra entendu sur le réseau
/// local : seules celles-là peuvent être appelées, jamais le reste du réseau.
pub fn is_lan_peer(ip: Ipv4Addr) -> bool {
    heard_ips().lock().is_ok_and(|s| s.contains(&ip))
}

/// Démarre la diffusion et l'écoute dans leur propre fil. Sans le port
/// (déjà pris, réseau absent), le service continue sans découverte locale.
pub fn start(found: PeerList, fiche_port: u16) {
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, LAN_PORT)) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("réseau local : port {LAN_PORT} indisponible ({e})");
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
        .spawn(move || run(&socket, &found, &me, fiche_port));
}

fn run(socket: &UdpSocket, found: &PeerList, me: &str, fiche_port: u16) {
    let shout = format!("{PREFIX}{me}:{fiche_port}");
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
                heard.insert(peer, Instant::now());
            }
        }
        heard.retain(|_, at| at.elapsed() < FORGET_AFTER);
        if let Ok(mut ips) = heard_ips().lock() {
            *ips = heard.keys().map(|p| *p.ip()).collect();
        }
        merge(found, &heard);
    }
}

/// Lit un cri reçu : le pair (adresse d'envoi, port annoncé), sauf si c'est
/// ce service lui-même ou une adresse qui n'est pas du réseau local.
fn parse(packet: &[u8], from: Ipv4Addr, me: &str) -> Option<SocketAddrV4> {
    let text = std::str::from_utf8(packet).ok()?.strip_prefix(PREFIX)?;
    let (id, port) = text.split_once(':')?;
    let port: u16 = port.parse().ok()?;
    let local = from.is_private() && !from.is_loopback();
    (id != me && local && port >= 1024).then(|| SocketAddrV4::new(from, port))
}

/// Range les pairs locaux dans la liste commune, à côté de ceux du DHT
/// (qui sont tous publics), et retire ceux qui se sont tus.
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

/// Identifiant de ce lancement, pour reconnaître ses propres cris.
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
    fn lit_un_cri_du_reseau_local() {
        let ip = Ipv4Addr::new(192, 168, 1, 20);
        let peer = parse(b"veldra-lan:v1:abc:47812", ip, "moi");
        assert_eq!(peer, Some(SocketAddrV4::new(ip, 47812)));
        // Son propre cri, une adresse publique, un port réservé : ignorés.
        assert_eq!(parse(b"veldra-lan:v1:moi:47812", ip, "moi"), None);
        assert_eq!(
            parse(b"veldra-lan:v1:abc:47812", Ipv4Addr::new(8, 8, 8, 8), "moi"),
            None
        );
        assert_eq!(parse(b"veldra-lan:v1:abc:80", ip, "moi"), None);
        assert_eq!(parse(b"autre chose", ip, "moi"), None);
    }

    #[test]
    fn garde_les_pairs_du_dht() {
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
