//! Demandes de partage, sans serveur : quand un téléchargement n'a personne
//! pour l'envoyer, le logiciel l'annonce sur le DHT à une adresse dérivée du
//! fichier. Chaque Veldra consulte les adresses de ses propres partages et
//! prévient son utilisateur que quelqu'un attend : « restez en partage ».
//! Le téléchargement reprend seul dès qu'un partageur est en ligne.
//!
//! L'annonce ne contient que l'adresse réseau du demandeur, comme toute
//! annonce BitTorrent ; elle expire d'elle-même si on ne la renouvelle pas.

#![allow(deprecated)]

use std::collections::HashSet;
use std::thread;
use std::time::Duration;

use mainline::{Dht, Id};

use crate::node::{others_at, SharedStatus};
use crate::shares::Shares;
use crate::torrent::Engine;

const PREFIX: &str = "veldra:demande:v1:";
const FIRST_AFTER: Duration = Duration::from_secs(60);
/// Les annonces DHT durent environ 30 minutes : on les renouvelle avant.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// Adresse DHT des demandes pour un fichier (empreinte en hexadécimal).
pub fn want_key(info_hash: &str) -> [u8; 20] {
    sha1_smol::Sha1::from(format!("{PREFIX}{}", info_hash.to_lowercase()))
        .digest()
        .bytes()
}

pub fn start(dht: Dht, engine: Engine, shares: Shares, status: SharedStatus, port: u16) {
    let _ = thread::Builder::new()
        .name("demandes".into())
        .spawn(move || {
            thread::sleep(FIRST_AFTER);
            loop {
                for hash in engine.waiting() {
                    let _ = dht.announce_peer(Id::from(want_key(&hash)), Some(port));
                }
                let wanted: HashSet<String> = shares
                    .list()
                    .into_iter()
                    .filter(|s| s.status == "partage" && !s.info_hash.is_empty())
                    .filter(|s| !others_at(&dht, Id::from(want_key(&s.info_hash)), port).is_empty())
                    .map(|s| s.info_hash)
                    .collect();
                if let Ok(mut s) = status.write() {
                    s.wanted_shares = wanted.len() as u32;
                }
                shares.set_wanted(wanted);
                thread::sleep(EVERY);
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use mainline::Testnet;

    #[test]
    fn sharer_sees_the_request() {
        let testnet = Testnet::builder(10).build().unwrap();
        let node = || {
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
        let (requester, sharer) = (node(), node());
        let hash = "ab".repeat(20);
        let target = Id::from(want_key(&hash));
        assert!(others_at(&sharer, target, 1002).is_empty());
        requester.announce_peer(target, Some(1001)).unwrap();
        assert_eq!(others_at(&sharer, target, 1002).len(), 1);
        assert_eq!(want_key(&hash), want_key(&hash.to_uppercase()));
    }
}
