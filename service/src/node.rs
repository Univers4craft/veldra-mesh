//! DHT node: joins the BitTorrent mainline network, measures its state and
//! announces itself at the day's rendezvous point to find the other Veldra instances.

// The synchronous mainline API (marked "deprecated" in favor of async)
// is enough in this dedicated thread and avoids pulling in an async runtime.
#![allow(deprecated)]

use std::collections::HashSet;
use std::net::SocketAddrV4;
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::{Duration, Instant};

use mainline::{Dht, Id};
use veldra_core::local_api::NetStatus;

use crate::peers::PeerList;
use crate::rendezvous;

const REFRESH: Duration = Duration::from_secs(5);
const ANNOUNCE_EVERY: Duration = Duration::from_secs(15 * 60);
const FIRST_ANNOUNCE_AFTER: Duration = Duration::from_secs(20);

pub type SharedStatus = Arc<RwLock<NetStatus>>;

/// Starts the node in its own thread and returns the shared state. The
/// other services found at the rendezvous are stored in `found`.
///
/// The node listens on `dht_port` (UDP) so it can be opened in the router;
/// if that port is taken, it picks a random free port.
///
/// `rendezvous_key`: see `rendezvous`; empty by default (public network).
pub fn start(
    found: PeerList,
    dht_port: u16,
    listing_port: u16,
    rendezvous_key: String,
) -> std::io::Result<(SharedStatus, Dht)> {
    let mut builder = Dht::builder();
    builder.port(dht_port);
    // Network lab (tests): a private DHT instead of the global DHT.
    if let Ok(list) = std::env::var("VELDRA_DHT_AMORCE") {
        let nodes: Vec<String> = list.split(',').map(|s| s.trim().to_owned()).collect();
        builder.bootstrap(&nodes);
    }
    match crate::vpn::bind_ip() {
        // VPN cut: the node stays on this PC, contacting nobody.
        Some(_) if crate::vpn::is_cut() => {
            builder
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .bootstrap::<std::net::SocketAddr>(&[]);
        }
        Some(ip) => {
            // Also bound to the VPN adapter, before any send (vpn.rs).
            builder
                .bind_address(ip)
                .socket_hook(crate::vpn::dht_socket_hook);
        }
        None => {}
    }
    let dht = match builder.build() {
        Ok(dht) => dht,
        Err(e) => {
            eprintln!("port DHT {dht_port} indisponible ({e}), port au hasard");
            builder.port(0);
            builder.build()?
        }
    };
    let status = start_with(dht.clone(), found, listing_port, rendezvous_key)?;
    Ok((status, dht))
}

fn start_with(
    dht: Dht,
    found: PeerList,
    listing_port: u16,
    rendezvous_key: String,
) -> std::io::Result<SharedStatus> {
    let status: SharedStatus = Arc::new(RwLock::new(NetStatus {
        state: "connexion".into(),
        version: veldra_core::release::VERSION.into(),
        build: veldra_core::release::current_build(),
        ..NetStatus::default()
    }));
    let shared = Arc::clone(&status);
    thread::Builder::new()
        .name("noeud-dht".into())
        .spawn(move || run(dht, shared, found, listing_port, &rendezvous_key))?;
    Ok(status)
}

fn run(dht: Dht, status: SharedStatus, found: PeerList, listing_port: u16, rendezvous_key: &str) {
    let started = Instant::now();
    let mut next_announce = Instant::now() + FIRST_ANNOUNCE_AFTER;

    loop {
        let bootstrapped = dht.bootstrapped();
        if bootstrapped && Instant::now() >= next_announce {
            // A peer announced with a local or reserved address is never
            // called: we do not let the DHT steer the service toward the router,
            // the local network or the PC itself.
            // A peer already reached through Iroh is no longer called over the old
            // HTTP path (see `quic`).
            let others: Vec<SocketAddrV4> = meet_others_on(&dht, listing_port, rendezvous_key)
                .into_iter()
                .filter(|p| veldra_core::network::is_public_ipv4(*p.ip()) && p.port() != 0)
                .filter(|p| !crate::quic::covered(*p))
                .collect();
            if let Ok(mut f) = found.write() {
                // Local network peers (private addresses) come from
                // `lan`, Iroh aliases from `quic`: we keep them.
                f.retain(|p| p.ip().is_private() || crate::quic::is_alias(*p));
                f.extend(others);
            }
            next_announce = Instant::now() + ANNOUNCE_EVERY;
        }

        let info = dht.info();
        let nodes = dht.to_bootstrap().len() as u32;
        if let Ok(mut s) = status.write() {
            s.state = if bootstrapped && nodes > 0 {
                "connecte"
            } else {
                "connexion"
            }
            .into();
            s.dht_nodes = nodes;
            s.dht_size = info.dht_size_estimate().0 as u64;
            // The DHT test (a ping sent back to itself through the router) fails
            // on many routers even with ports open: an obtained UPnP redirect
            // or an Internet peer coming to see us is enough to prove
            // that this PC is reachable.
            let open = s.upnp == "ouvert" || crate::peers::inbound_recently();
            s.firewalled = info.firewalled() && !open;
            s.peers = found.read().map(|f| f.len() as u32).unwrap_or(0);
            s.uptime_secs = started.elapsed().as_secs();
        }
        thread::sleep(REFRESH);
    }
}

/// Announces itself at the day's rendezvous (with the listing server port) and
/// returns the other software instances present.
fn meet_others_on(dht: &Dht, port: u16, rendezvous_key: &str) -> Vec<SocketAddrV4> {
    let target = Id::from(rendezvous::today_info_hash(rendezvous_key));
    if let Err(e) = dht.announce_peer(target, Some(port)) {
        eprintln!("rendezvous announce failed: {e}");
    }
    others_at(dht, target, port)
}

/// Peers announced at `target`, except this PC itself (including old
/// announcements on another port: same public or local address).
pub fn others_at(dht: &Dht, target: Id, port: u16) -> Vec<SocketAddrV4> {
    let info = dht.info();
    let mut mine = vec![*info.local_addr().ip()];
    if let Some(public) = info.public_address() {
        mine.push(*public.ip());
    }
    let mut seen = HashSet::new();
    for batch in dht.get_peers(target) {
        seen.extend(batch.into_iter().filter(|p| {
            let me = mine.contains(p.ip()) && (p.port() == port || is_internet(p.ip()));
            !me
        }));
    }
    seen.into_iter().collect()
}

/// Internet address (neither local nor private): two announcements from the same
/// public address come from this PC.
fn is_internet(ip: &std::net::Ipv4Addr) -> bool {
    !(ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified())
}

#[cfg(test)]
mod tests {
    use super::*;
    use mainline::Testnet;

    #[test]
    fn two_veldras_find_each_other_at_the_rendezvous() {
        let testnet = Testnet::builder(10).build().unwrap();
        let node = |_: u8| {
            // On 127.0.0.1 like the testnet, and bootstrapped before use: on
            // Windows a brand new node sometimes misses its first drop otherwise.
            let dht = Dht::builder()
                .bootstrap(&testnet.bootstrap)
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .build()
                .unwrap();
            #[allow(deprecated)]
            let bootstrapped_ok = dht.bootstrapped();
            assert!(bootstrapped_ok, "bootstrap on the testnet");
            dht
        };
        let (a, b) = (node(0), node(1));
        meet_others_on(&a, 1001, "");
        assert_eq!(meet_others_on(&b, 1002, "").len(), 1, "b doit voir a");
        assert_eq!(meet_others_on(&a, 1001, "").len(), 1, "a doit voir b");
    }

    /// With a different network word, two Veldra instances do not find each other: they
    /// are no longer at the same rendezvous.
    #[test]
    fn different_network_words_do_not_find_each_other() {
        let testnet = Testnet::builder(10).build().unwrap();
        let node = |_: u8| {
            // On 127.0.0.1 like the testnet, and bootstrapped before use: on
            // Windows a brand new node sometimes misses its first drop otherwise.
            let dht = Dht::builder()
                .bootstrap(&testnet.bootstrap)
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .build()
                .unwrap();
            #[allow(deprecated)]
            let bootstrapped_ok = dht.bootstrapped();
            assert!(bootstrapped_ok, "bootstrap on the testnet");
            dht
        };
        let (a, b) = (node(0), node(1));
        meet_others_on(&a, 1001, "mot-a");
        assert_eq!(
            meet_others_on(&b, 1002, "mot-b").len(),
            0,
            "different words"
        );
    }
}
