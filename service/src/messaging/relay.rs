//! Exchanges between services: sending mail, surveying presence, pending
//! mail and the latest room messages.
//!
//! A service behind a closed router cannot be reached: it therefore sends
//! its own presence to the others and comes to collect what is waiting for it.

use std::collections::{HashMap, HashSet};
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use veldra_core::messaging::ChatMessage;

use super::directory::Route;
use super::listings::{ListingChat, BACKLOG};
use super::public::{Envelope, Presences};
use super::{now, Letter, Messaging};
use crate::peers::PeerList;

const EXCHANGE_EVERY: Duration = Duration::from_secs(30);
const FIRST_EXCHANGE_AFTER: Duration = Duration::from_secs(15);
const DELIVER_EVERY: Duration = Duration::from_secs(15);
const MAX_PEERS: usize = 50;
const MAX_REPLY: usize = 16 * 1024 * 1024;
/// The history of a followed listing room is surveyed from a given service
/// at most once per this delay.
const LISTING_REFETCH: u64 = 10 * 60;
/// (service, room) pairs already surveyed that are kept at most: services
/// come and go for weeks without a restart. Beyond that, we
/// forget everything (a history surveyed twice is deduplicated).
const MAX_FETCHED: usize = 20_000;

pub fn start(rt: &tokio::runtime::Handle, m: Arc<Messaging>, peers: PeerList, port: u16) {
    let Ok(client) = crate::safe_http::peer_client(Duration::from_secs(10), Duration::from_secs(4))
    else {
        return;
    };
    rt.spawn(deliver_loop(m.clone(), client.clone()));
    rt.spawn(exchange_loop(m, client, peers, port));
}

async fn deliver_loop(m: Arc<Messaging>, client: reqwest::Client) {
    loop {
        let _ = tokio::time::timeout(DELIVER_EVERY, m.wake.notified()).await;
        deliver_due(&m, &client).await;
    }
}

/// Tries to send everything that is due, after doing the proof of work
/// of the private messages that do not have one yet.
async fn deliver_due(m: &Arc<Messaging>, client: &reqwest::Client) {
    let stamper = m.clone();
    let _ = tokio::task::spawn_blocking(move || stamper.stamp_pending()).await;
    let now = now();
    let due = match m.store.lock().map(|s| s.due(now)) {
        Ok(Ok(due)) => due,
        _ => return,
    };
    for pending in due {
        let Ok(letter) = serde_json::from_str::<Letter>(&pending.letter) else {
            drop_letter(m, pending.id);
            continue;
        };
        let sent = match m.route_for(&pending) {
            Some((_, Route::Local)) => {
                m.receive(letter);
                true
            }
            Some((node, Route::Direct(addr))) => push(m, client, addr, &node, &letter).await,
            None => false,
        };
        if let Ok(store) = m.store.lock() {
            let _ = if sent {
                store.delivered(pending.id)
            } else {
                store.retry_later(pending.id, pending.tries, now)
            };
        }
    }
}

fn drop_letter(m: &Messaging, id: i64) {
    if let Ok(store) = m.store.lock() {
        let _ = store.delivered(id);
    }
}

async fn push(
    m: &Messaging,
    client: &reqwest::Client,
    addr: SocketAddrV4,
    node: &str,
    letter: &Letter,
) -> bool {
    if !m.may_call(addr) {
        return false;
    }
    let Some(sealed) = m.seal_for(node, letter) else {
        return false;
    };
    client
        .post(format!("http://{addr}/v1/courrier"))
        .json(&Envelope { sealed })
        .send()
        .await
        .is_ok_and(|r| r.status().is_success())
}

async fn exchange_loop(m: Arc<Messaging>, client: reqwest::Client, peers: PeerList, port: u16) {
    // Rooms already surveyed at each service, to avoid requesting everything again.
    let mut fetched: HashSet<(SocketAddrV4, String)> = HashSet::new();
    // Followed listing rooms: last survey at each service.
    let mut listing_fetched: HashMap<(SocketAddrV4, String), u64> = HashMap::new();
    tokio::time::sleep(FIRST_EXCHANGE_AFTER).await;
    loop {
        // Disk sleep: relayed mail waits for the session.
        crate::disk_sleep::wait_session().await;
        let now = now();
        let watched = m.watched_listings(now);
        listing_fetched.retain(|(_, room), at| {
            watched.contains(room) && now.saturating_sub(*at) < LISTING_REFETCH
        });
        if fetched.len() > MAX_FETCHED {
            fetched.clear();
        }
        if let Ok(mut d) = m.directory.lock() {
            d.prune(now);
        }
        let mine = m.presences(port);
        if !mine.users.is_empty() {
            let rooms = m
                .directory
                .lock()
                .map(|d| d.local_rooms())
                .unwrap_or_default();
            let mut targets: Vec<SocketAddrV4> =
                peers.read().map(|p| p.clone()).unwrap_or_default();
            targets.extend(
                m.directory
                    .lock()
                    .map(|d| d.remote_routes())
                    .unwrap_or_default(),
            );
            targets.retain(|t| m.may_call(*t) && t.port() != 0);
            targets.sort();
            targets.dedup();
            let mut tasks = tokio::task::JoinSet::new();
            for peer in targets.into_iter().take(MAX_PEERS) {
                let (m, client) = (m.clone(), client.clone());
                let mine = serde_json::to_value(&mine).unwrap_or_default();
                let rooms: Vec<String> = rooms
                    .iter()
                    .filter(|r| !fetched.contains(&(peer, (*r).clone())))
                    .cloned()
                    .collect();
                let listings: Vec<String> = watched
                    .iter()
                    .filter(|r| !listing_fetched.contains_key(&(peer, (*r).clone())))
                    .cloned()
                    .collect();
                tasks.spawn(async move {
                    let ok = exchange(&m, &client, peer, &mine, &rooms, &listings).await;
                    let done = if ok {
                        (rooms, listings)
                    } else {
                        Default::default()
                    };
                    (peer, done)
                });
            }
            while let Some(Ok((peer, (rooms, listings)))) = tasks.join_next().await {
                fetched.extend(rooms.into_iter().map(|r| (peer, r)));
                listing_fetched.extend(listings.into_iter().map(|r| ((peer, r), now)));
            }
        }
        // A listing room open in the application does not wait for the next
        // round.
        let _ = tokio::time::timeout(EXCHANGE_EVERY, m.exchange_now.notified()).await;
    }
}

/// A complete exchange with a service. False if it does not answer.
async fn exchange(
    m: &Messaging,
    client: &reqwest::Client,
    peer: SocketAddrV4,
    mine: &serde_json::Value,
    rooms: &[String],
    listings: &[String],
) -> bool {
    let Ok(theirs) = get::<Presences>(client, &format!("http://{peer}/v1/presence")).await else {
        return false;
    };
    let their_node = theirs.node.clone();
    m.merge(peer, theirs);
    let _ = client
        .post(format!("http://{peer}/v1/presence"))
        .json(mine)
        .send()
        .await;

    let me = m.node_hex.clone();
    // Proof that this service holds the key of `me`: without it, the other
    // service gives us the mail but keeps it until it expires.
    let at = now().to_string();
    let proof = veldra_core::seal::decode_public(&their_node)
        .and_then(|key| {
            m.node
                .proof_for(&key, &super::public::pickup_context(&me, &at))
        })
        .map(|p| format!("&t={at}&preuve={}", hex::encode(p)))
        .unwrap_or_default();
    let pickup = format!("http://{peer}/v1/attente?noeud={me}{proof}");
    if let Ok(env) = get::<Envelope>(client, &pickup).await {
        for letter in m.open_from::<Vec<Letter>>(&env.sealed).unwrap_or_default() {
            m.receive_from(letter, Some(&crate::quic::provenance_of_peer(peer)));
        }
    }
    for room in rooms {
        let url = format!("http://{peer}/v1/salon?noeud={me}&salon={room}");
        if let Ok(env) = get::<Envelope>(client, &url).await {
            for message in m
                .open_from::<Vec<ChatMessage>>(&env.sealed)
                .unwrap_or_default()
                .into_iter()
                .filter(|msg| &msg.room == room)
            {
                m.receive(Letter::Chat {
                    message: Box::new(message),
                });
            }
        }
    }
    for room in listings {
        let url = format!("http://{peer}/v1/salon-fiche?noeud={me}&salon={room}");
        if let Ok(env) = get::<Envelope>(client, &url).await {
            for chat in m
                .open_from::<Vec<ListingChat>>(&env.sealed)
                .unwrap_or_default()
                .into_iter()
                .filter(|c| &c.message.room == room)
                .take(BACKLOG)
            {
                m.receive_listing(chat, None);
            }
        }
    }
    true
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
) -> anyhow::Result<T> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_REPLY, "réponse trop lourde");
    }
    Ok(serde_json::from_slice(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::messaging::{DirectMessage, Presence};
    use veldra_core::Identity;

    /// A test service: its messaging and its public server.
    fn service() -> (Arc<Messaging>, SocketAddrV4) {
        let m = Messaging::in_memory();
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let addr = match server.server_addr() {
            tiny_http::ListenAddr::IP(std::net::SocketAddr::V4(v4)) => v4,
            _ => unreachable!(),
        };
        let m2 = m.clone();
        std::thread::spawn(move || {
            for mut request in server.incoming_requests() {
                if let Some(r) = super::super::public::handle(&m2, &mut request) {
                    let _ = request.respond(r);
                }
            }
        });
        (m, addr)
    }

    fn sign_in(m: &Messaging, id: &Identity, pseudo: &str) {
        let p = Presence::new(id, pseudo, "fr", m.node_hex(), now());
        m.set_presence(p, true).unwrap();
    }

    #[test]
    fn chat_and_private_message_between_two_pcs() {
        let (a, addr_a) = service();
        let (b, addr_b) = service();
        let (alice, bob) = (Identity::generate(), Identity::generate());
        sign_in(&a, &alice, "alice");
        sign_in(&b, &bob, "bob");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let rooms = vec!["fr".to_owned()];

        // A message from Bob written before the two PCs find each other.
        let early = ChatMessage::new(&bob, "bob", "fr", "déjà là", None, now()).unwrap();
        b.post_chat(early).unwrap();

        // A finds B at the rendezvous: each then knows the other.
        let mine = serde_json::to_value(a.presences(addr_a.port())).unwrap();
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &rooms, &[])));
        assert_eq!(a.directory.lock().unwrap().remote_nodes_in("fr").len(), 1);
        assert_eq!(b.directory.lock().unwrap().remote_nodes_in("fr").len(), 1);
        // The room history has been surveyed.
        assert_eq!(a.rooms.lock().unwrap().recent("fr", now()).len(), 1);

        // Chat: Alice writes, the message arrives at Bob's.
        let hello = ChatMessage::new(&alice, "alice", "fr", "bonjour", None, now()).unwrap();
        a.post_chat(hello).unwrap();
        rt.block_on(deliver_due(&a, &client));
        let texts: Vec<String> = b
            .rooms
            .lock()
            .unwrap()
            .recent("fr", now())
            .into_iter()
            .map(|m| m.text)
            .collect();
        assert_eq!(texts[..2], ["déjà là", "bonjour"]);

        // Attachment: a .torrent goes through with the message, intact.
        let torrent = b"d4:infod4:name1:xee";
        let file = veldra_core::attachment::Attachment::new(
            "x.torrent",
            "application/x-bittorrent",
            torrent,
        )
        .unwrap();
        let with_file =
            ChatMessage::with_attachment(&alice, "alice", "fr", "", None, Some(file), now())
                .unwrap();
        a.post_chat(with_file).unwrap();
        rt.block_on(deliver_due(&a, &client));
        let got = b.rooms.lock().unwrap().recent("fr", now());
        assert_eq!(
            got.last()
                .unwrap()
                .attachment
                .as_ref()
                .unwrap()
                .bytes()
                .unwrap(),
            torrent
        );

        // Private message: only Bob can open it.
        let dm = DirectMessage::new(
            &alice,
            "alice",
            &bob.public_key_hex(),
            "secret",
            None,
            now(),
        )
        .unwrap();
        let sealed = dm.seal().unwrap();
        a.post_direct(
            &alice.public_key_hex(),
            &bob.public_key_hex(),
            &sealed.for_recipient,
            &sealed.for_sender,
        )
        .unwrap();
        rt.block_on(deliver_due(&a, &client));
        let inbox = b
            .store
            .lock()
            .unwrap()
            .mailbox(&bob.public_key_hex(), 0)
            .unwrap();
        assert_eq!(inbox.len(), 1);
        let raw = hex::decode(&inbox[0].sealed).unwrap();
        assert_eq!(DirectMessage::open(&bob, &raw).unwrap().text, "secret");
        assert!(DirectMessage::open(&alice, &raw).is_none());

        // Mail surveyed: B cannot reach A, A comes to fetch it.
        let reply =
            DirectMessage::new(&bob, "bob", &alice.public_key_hex(), "reçu", None, now()).unwrap();
        let sealed = reply.seal().unwrap();
        b.post_direct(
            &bob.public_key_hex(),
            &alice.public_key_hex(),
            &sealed.for_recipient,
            &sealed.for_sender,
        )
        .unwrap();
        // Without its proof of work, the letter is not given yet.
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &[], &[])));
        assert_eq!(
            a.store
                .lock()
                .unwrap()
                .mailbox(&alice.public_key_hex(), 0)
                .unwrap()
                .len(),
            1
        );
        b.stamp_pending();
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &[], &[])));
        let inbox = a
            .store
            .lock()
            .unwrap()
            .mailbox(&alice.public_key_hex(), 0)
            .unwrap();
        let texts: Vec<String> = inbox
            .iter()
            .filter_map(|s| DirectMessage::open(&alice, &hex::decode(&s.sealed).unwrap()))
            .map(|m| m.text)
            .collect();
        assert_eq!(texts, ["secret", "reçu"]);
    }

    #[test]
    fn listing_room_between_two_pcs() {
        let (a, addr_a) = service();
        let (b, addr_b) = service();
        let (alice, bob) = (Identity::generate(), Identity::generate());
        sign_in(&a, &alice, "alice");
        sign_in(&b, &bob, "bob");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let room = "ab".repeat(20);
        let say = |id: &Identity, who: &str, text: &str| {
            ChatMessage::new(id, who, &room, text, None, now()).unwrap()
        };

        // Written at B before the two PCs know each other.
        b.post_listing(say(&bob, "bob", "sous-titres FR ok"))
            .unwrap();
        // Alice opens the listing: the room is followed, its history surveyed.
        assert!(a.listing_messages(&room).is_empty());
        let mine = serde_json::to_value(a.presences(addr_a.port())).unwrap();
        let listings = a.watched_listings(now());
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &[], &listings)));
        assert_eq!(a.listing_messages(&room)[0].text, "sous-titres FR ok");

        // Alice writes: B announced it, the message goes to it.
        a.post_listing(say(&alice, "alice", "merci !")).unwrap();
        rt.block_on(deliver_due(&a, &client));
        let texts: Vec<String> = b
            .listing_messages(&room)
            .into_iter()
            .map(|m| m.text)
            .collect();
        assert_eq!(texts, ["sous-titres FR ok", "merci !"]);

        // A listing message slipped into the ordinary chat (without proof)
        // is refused.
        let sneaky = Letter::Chat {
            message: Box::new(say(&alice, "alice", "pub")),
        };
        assert!(rt.block_on(push(&a, &client, addr_b, b.node_hex(), &sneaky)));
        assert_eq!(b.listing_messages(&room).len(), 2);
        assert!(b.post_chat(say(&bob, "bob", "x")).is_err());
    }

    #[test]
    fn pickup_by_another_service_does_not_shorten_the_mail() {
        let (a, addr_a) = service();
        let (b, addr_b) = service();
        let (alice, bob) = (Identity::generate(), Identity::generate());
        sign_in(&a, &alice, "alice");
        sign_in(&b, &bob, "bob");
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let mine = serde_json::to_value(a.presences(addr_a.port())).unwrap();
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &[], &[])));

        // Bob writes to Alice: B keeps the letter until A collects it.
        let dm =
            DirectMessage::new(&bob, "bob", &alice.public_key_hex(), "x", None, now()).unwrap();
        let sealed = dm.seal().unwrap();
        b.post_direct(
            &bob.public_key_hex(),
            &alice.public_key_hex(),
            &sealed.for_recipient,
            &sealed.for_sender,
        )
        .unwrap();
        b.stamp_pending();
        let later = now() + 2 * 3600;
        let pending = || b.store.lock().unwrap().all_pending(later).unwrap().len();
        assert_eq!(pending(), 1);
        let node = a.node_hex().to_owned();
        let url = |q: &str| format!("http://{addr_b}/v1/attente?noeud={node}{q}");

        // Without proof (old version, or a third party): served, not shortened.
        let r = rt.block_on(client.get(url("")).send()).unwrap();
        assert!(r.status().is_success());
        assert_eq!(pending(), 1);
        // False proof: refused.
        let fake = format!("&t={}&preuve={}", now(), "00".repeat(32));
        let r = rt.block_on(client.get(url(&fake)).send()).unwrap();
        assert_eq!(r.status(), 400);
        assert_eq!(pending(), 1);
        // The real service proves who it is: the survey shortens the mail.
        assert!(rt.block_on(exchange(&a, &client, addr_b, &mine, &[], &[])));
        assert_eq!(pending(), 0);
    }

    #[test]
    fn refused_private_message_is_not_acknowledged() {
        let (a, _) = service();
        let (b, addr_b) = service();
        let bob = Identity::generate();
        sign_in(&b, &bob, "bob");
        let to = bob.public_key_hex();
        let sealed = "00".repeat(veldra_core::seal::OVERHEAD + 8);
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();

        // Sent by a version without proof of work (0.3.1 and earlier):
        // refused, and the sender does not believe it delivered.
        let old = Letter::Direct {
            to: to.clone(),
            sealed: sealed.clone(),
            work: None,
        };
        assert!(!rt.block_on(push(&a, &client, addr_b, b.node_hex(), &old)));

        // With its proof: acknowledged, and acknowledged again if resent.
        let worked = Letter::Direct {
            work: Some(super::super::Work::make(&to, &sealed, now())),
            to,
            sealed,
        };
        assert!(rt.block_on(push(&a, &client, addr_b, b.node_hex(), &worked)));
        assert!(rt.block_on(push(&a, &client, addr_b, b.node_hex(), &worked)));
    }
}
