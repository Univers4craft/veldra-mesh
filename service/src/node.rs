//! Nœud DHT : rejoint le réseau mainline de BitTorrent, mesure son état et
//! s'annonce au point de rendez-vous du jour pour trouver les autres Veldra.

// L'API synchrone de mainline (marquée « dépréciée » au profit de l'async)
// suffit dans ce fil dédié et évite d'embarquer un moteur async.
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

/// Démarre le nœud dans son propre fil et renvoie l'état partagé. Les
/// autres services trouvés au rendez-vous sont rangés dans `found`.
///
/// Le nœud écoute sur `dht_port` (UDP) pour pouvoir être ouvert dans la box ;
/// si ce port est pris, il prend un port libre au hasard.
///
/// `rendezvous_key` : voir `rendezvous` ; vide par défaut (réseau public).
pub fn start(
    found: PeerList,
    dht_port: u16,
    listing_port: u16,
    rendezvous_key: String,
) -> std::io::Result<(SharedStatus, Dht)> {
    let mut builder = Dht::builder();
    builder.port(dht_port);
    // Laboratoire réseau (tests) : un DHT privé au lieu du DHT mondial.
    if let Ok(list) = std::env::var("VELDRA_DHT_AMORCE") {
        let nodes: Vec<String> = list.split(',').map(|s| s.trim().to_owned()).collect();
        builder.bootstrap(&nodes);
    }
    match crate::vpn::bind_ip() {
        // VPN coupé : le nœud reste sur ce PC, sans contacter personne.
        Some(_) if crate::vpn::is_cut() => {
            builder
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .bootstrap::<std::net::SocketAddr>(&[]);
        }
        Some(ip) => {
            // Lié aussi à la carte du VPN, avant tout envoi (vpn.rs).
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
            // Un pair annoncé avec une adresse locale ou réservée n'est jamais
            // appelé : on ne laisse pas le DHT diriger le service vers la box,
            // le réseau local ou le PC lui-même.
            // Un pair déjà joint par Iroh n'est plus appelé par l'ancienne
            // voie HTTP (voir `quic`).
            let others: Vec<SocketAddrV4> = meet_others_on(&dht, listing_port, rendezvous_key)
                .into_iter()
                .filter(|p| veldra_core::network::is_public_ipv4(*p.ip()) && p.port() != 0)
                .filter(|p| !crate::quic::covered(*p))
                .collect();
            if let Ok(mut f) = found.write() {
                // Les pairs du réseau local (adresses privées) viennent de
                // `lan`, les alias Iroh de `quic` : on les garde.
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
            // Le test de la DHT (un ping renvoyé à soi-même par la box) échoue
            // sur bien des box même ports ouverts : une redirection UPnP
            // obtenue ou un pair d'Internet venu nous voir suffit à prouver
            // que ce PC est joignable.
            let open = s.upnp == "ouvert" || crate::peers::inbound_recently();
            s.firewalled = info.firewalled() && !open;
            s.peers = found.read().map(|f| f.len() as u32).unwrap_or(0);
            s.uptime_secs = started.elapsed().as_secs();
        }
        thread::sleep(REFRESH);
    }
}

/// S'annonce au rendez-vous du jour (avec le port du serveur de fiches) et
/// renvoie les autres logiciels présents.
fn meet_others_on(dht: &Dht, port: u16, rendezvous_key: &str) -> Vec<SocketAddrV4> {
    let target = Id::from(rendezvous::today_info_hash(rendezvous_key));
    if let Err(e) = dht.announce_peer(target, Some(port)) {
        eprintln!("annonce au rendez-vous impossible : {e}");
    }
    others_at(dht, target, port)
}

/// Pairs annoncés à `target`, sauf ce PC lui-même (y compris d'anciennes
/// annonces sur un autre port : même adresse publique ou locale).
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

/// Adresse d'Internet (ni locale, ni privée) : deux annonces depuis la même
/// adresse publique viennent de ce PC.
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
            // Sur 127.0.0.1 comme le testnet, et amorcé avant usage : sous
            // Windows un nœud tout neuf rate sinon parfois son premier dépôt.
            let dht = Dht::builder()
                .bootstrap(&testnet.bootstrap)
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .build()
                .unwrap();
            #[allow(deprecated)]
            let bootstrapped_ok = dht.bootstrapped();
            assert!(bootstrapped_ok, "amorçage sur le testnet");
            dht
        };
        let (a, b) = (node(0), node(1));
        meet_others_on(&a, 1001, "");
        assert_eq!(meet_others_on(&b, 1002, "").len(), 1, "b doit voir a");
        assert_eq!(meet_others_on(&a, 1001, "").len(), 1, "a doit voir b");
    }

    /// Avec un mot de réseau différent, deux Veldra ne se trouvent pas : ils
    /// ne sont plus au même rendez-vous.
    #[test]
    fn different_network_words_do_not_find_each_other() {
        let testnet = Testnet::builder(10).build().unwrap();
        let node = |_: u8| {
            // Sur 127.0.0.1 comme le testnet, et amorcé avant usage : sous
            // Windows un nœud tout neuf rate sinon parfois son premier dépôt.
            let dht = Dht::builder()
                .bootstrap(&testnet.bootstrap)
                .bind_address(std::net::Ipv4Addr::LOCALHOST)
                .build()
                .unwrap();
            #[allow(deprecated)]
            let bootstrapped_ok = dht.bootstrapped();
            assert!(bootstrapped_ok, "amorçage sur le testnet");
            dht
        };
        let (a, b) = (node(0), node(1));
        meet_others_on(&a, 1001, "mot-a");
        assert_eq!(
            meet_others_on(&b, 1002, "mot-b").len(),
            0,
            "mots différents"
        );
    }
}
