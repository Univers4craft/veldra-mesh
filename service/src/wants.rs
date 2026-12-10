//! Share requests, without a server: when a download has nobody
//! to send it, the software announces it on the DHT at an address derived from the
//! file. Each Veldra node checks the addresses of its own shares and
//! warns its user that someone is waiting: "keep sharing".
//! The download resumes by itself as soon as a sharer is online.
//!
//! The announcement only contains the requester's network address, like any BitTorrent
//! announcement; it expires by itself if it is not renewed.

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
/// DHT announcements last about 30 minutes: they are renewed before that.
const EVERY: Duration = Duration::from_secs(10 * 60);

/// DHT address of the requests for a file (fingerprint in hexadecimal).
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
            // On 127.0.0.1 like the testnet, and bootstrapped before use: on
            // Windows a brand-new node sometimes misses its first drop otherwise.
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
        let (requester, sharer) = (node(), node());
        let hash = "ab".repeat(20);
        let target = Id::from(want_key(&hash));
        assert!(others_at(&sharer, target, 1002).is_empty());
        requester.announce_peer(target, Some(1001)).unwrap();
        assert_eq!(others_at(&sharer, target, 1002).len(), 1);
        assert_eq!(want_key(&hash), want_key(&hash.to_uppercase()));
    }
}
