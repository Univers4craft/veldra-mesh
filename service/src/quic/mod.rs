//! Social layer over Iroh: presence, chat, private messages, listings,
//! requests and updates travel in encrypted QUIC connections, with
//! hole punching and relays. BitTorrent is not affected.
//!
//! The protocol remains that of the listing server (HTTP), but it travels in
//! QUIC streams: each Iroh peer reached gets an "alias", a local address
//! `127.0.0.1:port`. Whatever connects to it goes out in a QUIC stream to
//! that peer, which hands it to its listing server. The rest of the service
//! (exchanges, messaging, updates) calls this alias like an ordinary peer
//! address. Ed25519 signatures and message sealing
//! (`seal`) do not change; Iroh adds transport encryption.
//!
//! No n0 server: the relays are the reachable Veldra instances (see
//! `relay`), found in the mainline DHT and step by step (see
//! `directory`). The old HTTP path (port 47812) stays open for
//! versions that do not speak Iroh yet; between two recent versions,
//! Iroh goes first: the HTTP address of a peer reached through Iroh is removed
//! from the peer list.

// The synchronous mainline API (marked "deprecated") is enough here, in
// blocking tasks, as in `node`.
#![allow(deprecated)]

pub mod directory;
pub mod front;
pub mod relay;

use std::collections::{HashMap, HashSet};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

use iroh::endpoint::{presets, Connection};
use iroh::{Endpoint, EndpointAddr, RelayMap, RelayMode, RelayUrl, SecretKey};
use tokio::net::TcpListener;

use self::directory::{Card, Directory, DirectoryPage};
use self::front::Origin;
use crate::node::SharedStatus;
use crate::peers::PeerList;

/// Stream protocol: the listing server's HTTP.
pub const ALPN: &[u8] = b"veldra/http/1";
const ROUND: Duration = Duration::from_secs(30);
const FIRST_ROUND_AFTER: Duration = Duration::from_secs(8);
/// First relay survey: the time for the DHT to learn whether this PC is reachable.
const FIRST_RELAYS_AFTER: u64 = 45;
const RELAYS_EVERY: u64 = 15 * 60;
const RELAYS_RETRY: u64 = 2 * 60;
const ASK_HTTP_EVERY: u64 = 15 * 60;
const GOSSIP_EVERY: u64 = 2 * 60;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Maximum duration of one step of a round.
const PHASE: Duration = Duration::from_secs(60);
const MAX_CONNS: usize = 96;
const TRIES_PER_ROUND: usize = 16;
const MAX_RELAYS_IN_MAP: usize = 8;
const MAX_LISTING_BYTES: usize = 512 * 1024;

/// Detailed log (VELDRA_IROH_DEBUG=1).
fn debug(args: std::fmt::Arguments) {
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("VELDRA_IROH_DEBUG").is_some()) {
        let t = now() % 86_400;
        eprintln!(
            "Iroh [{:02}:{:02}:{:02}] : {args}",
            t / 3600,
            t / 60 % 60,
            t % 60
        );
    }
}

fn now() -> u64 {
    crate::import::text::now()
}

/// Aliases and replaced HTTP addresses, read everywhere without waiting.
#[derive(Default)]
struct Aliases {
    by_addr: HashMap<SocketAddrV4, String>,
    by_id: HashMap<String, SocketAddrV4>,
    /// HTTP addresses of peers reached through Iroh: they are no longer called.
    covered: HashSet<SocketAddrV4>,
    /// Aliases whose connection goes through a relay (closed router, CGNAT).
    relayed: HashSet<SocketAddrV4>,
}

fn aliases() -> &'static RwLock<Aliases> {
    static A: OnceLock<RwLock<Aliases>> = OnceLock::new();
    A.get_or_init(RwLock::default)
}

/// True if this address is an alias of an Iroh peer (to be called like a peer).
pub fn is_alias(addr: SocketAddrV4) -> bool {
    aliases()
        .read()
        .is_ok_and(|a| a.by_addr.contains_key(&addr))
}

/// True if this HTTP peer is now reached through Iroh.
pub fn covered(addr: SocketAddrV4) -> bool {
    aliases().read().is_ok_and(|a| a.covered.contains(&addr))
}

/// True if this peer is only reached through an Iroh relay.
pub fn is_relayed(addr: SocketAddrV4) -> bool {
    aliases().read().is_ok_and(|a| a.relayed.contains(&addr))
}

/// Return address of a request that came through Iroh: the alias of its peer.
pub fn route_of(remote: Option<&SocketAddr>) -> Option<SocketAddrV4> {
    match front::origin(remote)? {
        Origin::Iroh(id) => aliases().read().ok()?.by_id.get(&hex::encode(id)).copied(),
        Origin::Direct(_) => None,
    }
}

/// Origin of a received request, for quotas: the /24 block for
/// the old HTTP path, the (proven) Iroh identifier for an Iroh peer.
pub fn provenance(remote: Option<&SocketAddr>) -> String {
    match front::origin(remote) {
        Some(Origin::Iroh(id)) => format!("iroh:{}", hex::encode(id)),
        Some(Origin::Direct(SocketAddr::V4(a))) => crate::messaging::quota::source_of(*a.ip()),
        // A subscriber gets a whole /64: counting per address would let
        // through as many quotas as they choose.
        Some(Origin::Direct(SocketAddr::V6(a))) => {
            let s = a.ip().segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        // Tests: direct call of the server, without a front door.
        None => match remote {
            Some(SocketAddr::V4(a)) if !a.ip().is_loopback() => {
                crate::messaging::quota::source_of(*a.ip())
            }
            _ => "inconnue".into(),
        },
    }
}

/// Origin of a peer we call: its Iroh identifier if it is reached
/// through Iroh (local alias), otherwise the /24 block of its address.
pub fn provenance_of_peer(peer: SocketAddrV4) -> String {
    match aliases()
        .read()
        .ok()
        .and_then(|a| a.by_addr.get(&peer).cloned())
    {
        Some(id) => format!("iroh:{id}"),
        None => crate::messaging::quota::source_of(*peer.ip()),
    }
}

/// IP address through which this Iroh peer is actually reached: that of a
/// direct path of the connection (validated by QUIC, so not an address
/// the peer could have chosen). None if the connection goes through a relay.
pub fn seen_ip(id: &str) -> Option<std::net::IpAddr> {
    let st = QUIC.get()?.state.lock().ok()?;
    let conn = st.conns.get(id)?;
    let paths = conn.paths();
    let mut direct: Vec<_> = paths.iter().filter(|p| p.is_ip()).collect();
    direct.sort_by_key(|p| !p.is_selected());
    direct.into_iter().find_map(|p| match p.remote_addr() {
        iroh::TransportAddr::Ip(a) => Some(a.ip().to_canonical()),
        _ => None,
    })
}

/// Real IP address of a peer in the list: its own for the HTTP path,
/// that of the direct Iroh path for an alias.
pub fn ip_of_peer(peer: SocketAddrV4) -> Option<std::net::IpAddr> {
    let id = aliases().read().ok()?.by_addr.get(&peer).cloned();
    match id {
        Some(id) => seen_ip(&id),
        None => Some(std::net::IpAddr::V4(*peer.ip())),
    }
}

/// Real IP address a received request comes from.
pub fn ip_of_origin(remote: Option<&SocketAddr>) -> Option<std::net::IpAddr> {
    match front::origin(remote)? {
        Origin::Direct(a) => Some(a.ip().to_canonical()),
        Origin::Iroh(id) => seen_ip(&hex::encode(id)),
    }
}

static QUIC: OnceLock<Arc<Quic>> = OnceLock::new();

pub struct Quic {
    endpoint: Endpoint,
    internal: SocketAddr,
    peers: PeerList,
    listing_port: u16,
    status: SharedStatus,
    dht: mainline::Dht,
    relay: Arc<relay::Local>,
    /// False behind a VPN: the relays would not go through it.
    relays_allowed: bool,
    rendezvous_key: String,
    state: Mutex<State>,
    client: reqwest::Client,
    allow_local: bool,
}

#[derive(Default)]
struct State {
    dir: Directory,
    conns: HashMap<String, Connection>,
    listeners: HashMap<String, tokio::task::AbortHandle>,
    connecting: HashSet<String>,
    in_map: Vec<RelayUrl>,
    own_relay: Option<RelayUrl>,
    /// Peers to whom we gave our card (per connection).
    told: HashSet<usize>,
    gossiped: HashMap<String, u64>,
}

/// Startup settings.
pub struct Start {
    pub data_dir: std::path::PathBuf,
    pub listing_port: u16,
    pub internal: SocketAddr,
    pub peers: PeerList,
    pub status: SharedStatus,
    pub dht: mainline::Dht,
    pub relay: Arc<relay::Local>,
    /// Network word (Settings › Network): also moves the relays'
    /// rendezvous. Empty: public network.
    pub rendezvous_key: String,
}

/// Starts Iroh. Without network (VPN cut) or on failure, the service
/// continues with the HTTP path only.
pub fn start(rt: &tokio::runtime::Handle, s: Start) {
    if crate::vpn::is_cut() {
        eprintln!("Iroh: VPN cut, nothing goes out");
        return;
    }
    rt.spawn(async move {
        match Quic::bind(s).await {
            Ok(q) => {
                eprintln!("Iroh: ready ({})", q.endpoint.id().fmt_short());
                let _ = QUIC.set(q.clone());
                tokio::spawn(accept_loop(q.clone()));
                tokio::spawn(round_loop(q));
            }
            Err(e) => eprintln!("Iroh indisponible ({e:#}), voie HTTP seule"),
        }
    });
}

impl Quic {
    async fn bind(s: Start) -> anyhow::Result<Arc<Self>> {
        let secret = load_or_create_key(&s.data_dir.join("iroh-key"))?;
        let vpn = crate::vpn::bind_ip();
        // VPN active: every Iroh UDP socket, re-creations included, is
        // also bound to the VPN card before being opened (vpn.rs).
        crate::vpn::install_iroh_socket_hook();
        let relays_allowed = vpn.is_none();
        let provider = iroh::tls::default_provider();
        let verifier: iroh_relay::tls::ServerCertVerifierBuilder =
            Arc::new(|p| Ok(Arc::new(relay::AnyCert(p)) as _));
        let ip = vpn.unwrap_or(Ipv4Addr::UNSPECIFIED);
        let builder = || {
            let mut b = Endpoint::builder(presets::Minimal)
                .crypto_provider(provider.clone())
                .secret_key(secret.clone())
                .alpns(vec![ALPN.to_vec()])
                .clear_address_lookup()
                .ca_tls_config(iroh::tls::CaTlsConfig::custom_server_cert_verifier(
                    verifier.clone(),
                ))
                .relay_mode(if relays_allowed {
                    RelayMode::Custom(RelayMap::empty())
                } else {
                    RelayMode::Disabled
                });
            if vpn.is_some() {
                b = b
                    .clear_ip_transports()
                    .portmapper_config(iroh::endpoint::PortmapperConfig::Disabled);
            }
            b
        };
        // Fixed UDP port (the listings one), so that it can be opened
        // in the router; if it is taken, a random port.
        let endpoint = match builder()
            .bind_addr(SocketAddrV4::new(ip, s.listing_port))?
            .bind()
            .await
        {
            Ok(e) => e,
            Err(e) => {
                eprintln!(
                    "Iroh : port UDP {} indisponible ({e}), port au hasard",
                    s.listing_port
                );
                builder()
                    .bind_addr(SocketAddrV4::new(ip, 0))?
                    .bind()
                    .await?
            }
        };
        let client =
            crate::safe_http::peer_client(Duration::from_secs(15), Duration::from_secs(5))?;
        Ok(Arc::new(Self {
            endpoint,
            internal: s.internal,
            peers: s.peers,
            listing_port: s.listing_port,
            status: s.status,
            dht: s.dht,
            relay: s.relay,
            relays_allowed,
            rendezvous_key: s.rendezvous_key,
            state: Mutex::new(State::default()),
            client,
            allow_local: std::env::var_os("VELDRA_IROH_LOCAL").is_some(),
        }))
    }

    fn id_hex(&self) -> String {
        hex::encode(self.endpoint.id().as_bytes())
    }

    /// Its own card. Local network addresses are only given to
    /// peers on the same network.
    fn my_card(&self, lan: bool) -> Card {
        let mut card = Card::from_addr(&self.endpoint.addr());
        card.relay = self.relay_as_seen(card.relay.take(), true);
        card.addrs.retain(|a| match a {
            SocketAddr::V4(v4) => {
                !v4.ip().is_loopback()
                    && (lan || self.allow_local || veldra_core::network::is_public_ipv4(*v4.ip()))
            }
            SocketAddr::V6(v6) => lan || veldra_core::network::is_public_ip((*v6.ip()).into()),
        });
        // A relay PC is reachable from the Internet: its public address
        // (seen by the DHT) goes first. Iroh does not always discover it alone,
        // because it would go through its own relay, hence through the public address
        // of its router seen from the inside, which many routers do not return.
        if let Some(public) = self.public_udp() {
            if !card.addrs.contains(&public) {
                card.addrs.insert(0, public);
                card.addrs.truncate(directory::MAX_ADDRS);
            }
        }
        card
    }

    /// Address of its own relay through the loopback.
    fn own_local_relay(&self) -> Option<RelayUrl> {
        relay::url_for(SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.listing_port))
    }

    /// Relay address as the others see it (public) <-> as this PC
    /// reaches it (local), for its own relay only.
    fn relay_as_seen(&self, raw: Option<String>, outward: bool) -> Option<String> {
        let raw = raw?;
        let st = self.state.lock().ok();
        let public = st
            .as_ref()
            .and_then(|s| s.own_relay.as_ref())
            .map(|u| u.to_string());
        let local = self.own_local_relay().map(|u| u.to_string());
        let (from, to) = if outward {
            (local, public)
        } else {
            (public, local)
        };
        match (from, to) {
            (Some(from), Some(to)) if raw == from => Some(to),
            _ => Some(raw),
        }
    }

    /// Public UDP address of Iroh when this PC is a relay (same IP as its
    /// relay, UDP port of the endpoint).
    fn public_udp(&self) -> Option<SocketAddr> {
        let own = self.state.lock().ok()?.own_relay.clone()?;
        let ip: Ipv4Addr = own.host_str()?.parse().ok()?;
        let port = self
            .endpoint
            .bound_sockets()
            .into_iter()
            .find(|a| a.is_ipv4())?
            .port();
        Some(SocketAddr::V4(SocketAddrV4::new(ip, port)))
    }

    /// Response to `GET /v1/iroh`.
    fn listing_for(&self, origin: Option<Origin>) -> DirectoryPage {
        let lan = matches!(origin, Some(Origin::Direct(SocketAddr::V4(a))) if a.ip().is_private());
        let me = self.my_card(lan);
        self.state
            .lock()
            .map(|s| s.dir.listing(me.clone(), now()))
            .unwrap_or(DirectoryPage {
                me: me,
                peers: Vec::new(),
                relays: Vec::new(),
            })
    }

    /// Stores an established connection (incoming or outgoing) and serves its streams.
    /// (Boxed: `adopt` -> alias -> `connect` -> `adopt` forms a loop
    /// of types that the compiler cannot resolve on its own.)
    fn adopt(
        self: &Arc<Self>,
        conn: Connection,
        card: Option<Card>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>> {
        let q = self.clone();
        Box::pin(async move { q.adopt_inner(conn, card).await })
    }

    async fn adopt_inner(self: Arc<Self>, conn: Connection, card: Option<Card>) -> bool {
        let id = hex::encode(conn.remote_id().as_bytes());
        if id == self.id_hex() {
            return false;
        }
        {
            let Ok(mut st) = self.state.lock() else {
                return false;
            };
            if st.conns.len() >= MAX_CONNS && !st.conns.contains_key(&id) {
                conn.close(1u32.into(), b"plein");
                return false;
            }
            st.conns.insert(id.clone(), conn.clone());
            st.dir.verified(&id, card, now());
        }
        self.ensure_alias(&id).await;
        let q = self.clone();
        tokio::spawn(async move { q.serve(id, conn).await });
        true
    }

    /// Passes each received stream to the local listing server.
    async fn serve(self: Arc<Self>, id: String, conn: Connection) {
        let raw: [u8; 32] = *conn.remote_id().as_bytes();
        while let Ok((send, recv)) = conn.accept_bi().await {
            let internal = self.internal;
            tokio::spawn(async move {
                if let Ok((tcp, _noted)) =
                    front::connect_internal(internal, Origin::Iroh(raw)).await
                {
                    let (r, w) = tcp.into_split();
                    front::pipe(recv, send, r, w, front::IDLE).await;
                }
            });
        }
        debug(format_args!(
            "link with {} closed: {}",
            &id[..10],
            conn.close_reason()
                .map(|r| r.to_string())
                .unwrap_or_else(|| "?".into())
        ));
        if let Ok(mut st) = self.state.lock() {
            if st
                .conns
                .get(&id)
                .is_some_and(|c| c.stable_id() == conn.stable_id())
            {
                st.conns.remove(&id);
            }
            st.told.remove(&conn.stable_id());
        }
    }

    /// Live connection to this peer, or a new attempt.
    async fn conn_for(self: &Arc<Self>, id: &str) -> Option<Connection> {
        for _ in 0..40 {
            let (live, busy) = {
                let st = self.state.lock().ok()?;
                (
                    st.conns
                        .get(id)
                        .filter(|c| c.close_reason().is_none())
                        .cloned(),
                    st.connecting.contains(id),
                )
            };
            if live.is_some() {
                return live;
            }
            if !busy {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        let card = self.state.lock().ok()?.dir.card(id)?;
        self.connect(card).await
    }

    async fn connect(self: &Arc<Self>, card: Card) -> Option<Connection> {
        let mut local = card.clone();
        local.relay = self.relay_as_seen(local.relay.take(), false);
        let addr: EndpointAddr = local.to_addr()?;
        {
            let mut st = self.state.lock().ok()?;
            if !st.connecting.insert(card.id.clone()) {
                return None;
            }
        }
        let pending = Connecting {
            q: self,
            id: card.id.clone(),
        };
        let result = tokio::time::timeout(CONNECT_TIMEOUT, self.endpoint.connect(addr, ALPN)).await;
        drop(pending);
        match result {
            Ok(Ok(conn)) => {
                debug(format_args!("joint {}", &card.id[..10]));
                self.adopt(conn.clone(), Some(card)).await.then_some(conn)
            }
            other => {
                debug(format_args!(
                    "failure towards {}: {}",
                    &card.id[..10],
                    match other {
                        Ok(Err(e)) => e.to_string(),
                        _ => "timed out".into(),
                    }
                ));
                if let Ok(mut st) = self.state.lock() {
                    st.dir.failed(&card.id, now());
                }
                None
            }
        }
    }

    /// Opens this peer's local alias if it does not exist, and puts it in the
    /// peer list in place of its HTTP address.
    async fn ensure_alias(self: &Arc<Self>, id: &str) {
        if aliases().read().is_ok_and(|a| a.by_id.contains_key(id)) {
            self.cover(id);
            return;
        }
        let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await else {
            return;
        };
        let Ok(SocketAddr::V4(addr)) = listener.local_addr() else {
            return;
        };
        let q = self.clone();
        let owned = id.to_owned();
        let task = tokio::spawn(async move { q.alias_loop(listener, owned).await });
        {
            let Ok(mut a) = aliases().write() else {
                return;
            };
            if a.by_id.contains_key(id) {
                task.abort();
                return;
            }
            a.by_id.insert(id.to_owned(), addr);
            a.by_addr.insert(addr, id.to_owned());
        }
        if let Ok(mut st) = self.state.lock() {
            st.listeners.insert(id.to_owned(), task.abort_handle());
        }
        if let Ok(mut list) = self.peers.write() {
            if !list.contains(&addr) {
                list.push(addr);
            }
        }
        self.cover(id);
    }

    /// Removes the HTTP addresses of this Iroh peer from the peer list.
    fn cover(&self, id: &str) {
        let direct = self
            .state
            .lock()
            .map(|s| s.dir.direct_of(id))
            .unwrap_or_default();
        if direct.is_empty() {
            return;
        }
        if let Ok(mut a) = aliases().write() {
            a.covered.extend(direct.iter().copied());
        }
        if let Ok(mut list) = self.peers.write() {
            list.retain(|p| !direct.contains(p));
        }
    }

    /// Closes the alias of a lost peer and gives its place back to its HTTP address.
    fn drop_alias(&self, id: &str) {
        let direct = self
            .state
            .lock()
            .map(|mut s| {
                if let Some(t) = s.listeners.remove(id) {
                    t.abort();
                }
                s.dir.direct_of(id)
            })
            .unwrap_or_default();
        let alias = aliases().write().ok().and_then(|mut a| {
            for d in &direct {
                a.covered.remove(d);
            }
            let alias = a.by_id.remove(id)?;
            a.by_addr.remove(&alias);
            a.relayed.remove(&alias);
            Some(alias)
        });
        if let Ok(mut list) = self.peers.write() {
            if let Some(alias) = alias {
                list.retain(|p| *p != alias);
            }
            for d in direct {
                if !list.contains(&d) {
                    list.push(d);
                }
            }
        }
    }

    async fn alias_loop(self: Arc<Self>, listener: TcpListener, id: String) {
        loop {
            let Ok((tcp, _)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            };
            let q = self.clone();
            let id = id.clone();
            tokio::spawn(async move {
                let _ = tcp.set_nodelay(true);
                let Some(conn) = q.conn_for(&id).await else {
                    return;
                };
                let Ok((send, recv)) = conn.open_bi().await else {
                    return;
                };
                let (r, w) = tcp.into_split();
                front::pipe(r, w, recv, send, front::IDLE).await;
            });
        }
    }

    /// Stores what a peer said about itself and about the others.
    fn absorb(&self, listing: DirectoryPage, from_lan: bool) -> Option<String> {
        let now = now();
        let me = self.id_hex();
        let mut st = self.state.lock().ok()?;
        let own = listing.me.sanitized(true, self.allow_local || from_lan);
        let id = own.as_ref().map(|c| c.id.clone());
        if let Some(card) = own.filter(|c| c.id != me) {
            st.dir.learn(card, now);
        }
        for card in listing.peers.into_iter().take(directory::MAX_LISTED) {
            if let Some(card) = card
                .sanitized(false, self.allow_local)
                .filter(|c| c.id != me)
            {
                st.dir.learn(card, now);
            }
        }
        for raw in listing.relays.into_iter().take(directory::MAX_RELAYS) {
            if let Some(url) = relay::parse_url(&raw, self.allow_local) {
                st.dir.add_relay(url.as_ref(), now);
            }
        }
        id
    }

    async fn fetch_listing(&self, peer: SocketAddrV4) -> anyhow::Result<DirectoryPage> {
        let mut resp = self
            .client
            .get(format!("http://{peer}/v1/iroh"))
            .send()
            .await?
            .error_for_status()?;
        let mut raw = Vec::new();
        while let Some(chunk) = resp.chunk().await? {
            raw.extend_from_slice(&chunk);
            anyhow::ensure!(raw.len() <= MAX_LISTING_BYTES, "liste trop lourde");
        }
        Ok(serde_json::from_slice(&raw)?)
    }

    /// One round: relays, HTTP peers to query, tracks to reach, exchanges.
    async fn round(self: &Arc<Self>, started: u64, next_relays: &mut u64) {
        let now = now();
        if now >= *next_relays && now.saturating_sub(started) >= FIRST_RELAYS_AFTER {
            // Bounded: a round must never stay blocked.
            let found = tokio::time::timeout(PHASE, self.refresh_relays())
                .await
                .unwrap_or(false);
            *next_relays = now + if found { RELAYS_EVERY } else { RELAYS_RETRY };
        }
        let _ = tokio::time::timeout(PHASE, self.sync_relay_map()).await;

        // Peers of the old path (DHT rendezvous, local network): do they speak Iroh?
        let direct: Vec<SocketAddrV4> = self
            .peers
            .read()
            .map(|p| p.iter().copied().filter(|a| !is_alias(*a)).collect())
            .unwrap_or_default();
        let mut covered_now: Vec<SocketAddrV4> = aliases()
            .read()
            .map(|a| a.covered.iter().copied().collect())
            .unwrap_or_default();
        covered_now.retain(|a| !direct.contains(a));
        let to_ask: Vec<SocketAddrV4> = {
            let st = self.state.lock();
            direct
                .into_iter()
                .chain(covered_now)
                .filter(|p| {
                    st.as_ref()
                        .is_ok_and(|s| s.dir.should_ask(*p, now, ASK_HTTP_EVERY))
                })
                .take(64)
                .collect()
        };
        let mut tasks = tokio::task::JoinSet::new();
        for peer in to_ask {
            let q = self.clone();
            tasks.spawn(async move {
                let listing = q.fetch_listing(peer).await.ok();
                let id = listing.and_then(|l| q.absorb(l, peer.ip().is_private()));
                if let Ok(mut st) = q.state.lock() {
                    st.dir.asked(peer, id.as_deref(), now);
                }
                if let Some(id) = id {
                    if aliases().read().is_ok_and(|a| a.by_id.contains_key(&id)) {
                        q.cover(&id);
                    }
                }
            });
        }
        finish(&mut tasks).await;

        // Tracks to reach.
        let due = {
            let st = self.state.lock();
            st.map(|s| {
                let live = |id: &str| s.conns.get(id).is_some_and(|c| c.close_reason().is_none());
                let busy = |id: &str| live(id) || s.connecting.contains(id);
                s.dir.due(now, &busy, TRIES_PER_ROUND)
            })
            .unwrap_or_default()
        };
        let mut tasks = tokio::task::JoinSet::new();
        for card in due {
            let q = self.clone();
            tasks.spawn(async move {
                q.connect(card).await;
            });
        }
        finish(&mut tasks).await;

        // Exchanges with connected peers: its card once, their lists
        // from time to time.
        let live: Vec<(String, Connection, bool, bool)> = self
            .state
            .lock()
            .map(|s| {
                s.conns
                    .iter()
                    .filter(|(_, c)| c.close_reason().is_none())
                    .map(|(id, c)| {
                        let tell = !s.told.contains(&c.stable_id());
                        let gossip = s
                            .gossiped
                            .get(id)
                            .is_none_or(|at| now.saturating_sub(*at) >= GOSSIP_EVERY);
                        (id.clone(), c.clone(), tell, gossip)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut tasks = tokio::task::JoinSet::new();
        for (id, conn, tell, gossip) in live {
            let Some(alias) = aliases()
                .read()
                .ok()
                .and_then(|a| a.by_id.get(&id).copied())
            else {
                continue;
            };
            let q = self.clone();
            tasks.spawn(async move {
                if tell {
                    let card = q.my_card(false);
                    let ok = q
                        .client
                        .post(format!("http://{alias}/v1/iroh"))
                        .json(&card)
                        .send()
                        .await
                        .is_ok_and(|r| r.status().is_success());
                    if ok {
                        if let Ok(mut st) = q.state.lock() {
                            st.told.insert(conn.stable_id());
                        }
                    }
                }
                if gossip {
                    match q.fetch_listing(alias).await {
                        Ok(listing) => {
                            debug(format_args!(
                                "list from {}: {} peers, {} relays",
                                &id[..10],
                                listing.peers.len(),
                                listing.relays.len()
                            ));
                            q.absorb(listing, false);
                        }
                        Err(e) => debug(format_args!("list from {}: {e:#}", &id[..10])),
                    }
                    if let Ok(mut st) = q.state.lock() {
                        st.gossiped.insert(id, now);
                    }
                }
            });
        }
        finish(&mut tasks).await;

        self.tidy(now);
    }

    /// Housekeeping and state for the interface.
    fn tidy(&self, now: u64) {
        let (stale, live, relayed) = {
            let Ok(mut st) = self.state.lock() else {
                return;
            };
            st.dir.prune(now);
            st.gossiped
                .retain(|_, at| now.saturating_sub(*at) < 2 * GOSSIP_EVERY);
            st.conns.retain(|_, c| c.close_reason().is_none());
            let stale: Vec<String> = st
                .listeners
                .keys()
                .filter(|id| !st.conns.contains_key(*id) && !st.dir.is_fresh(id, now))
                .cloned()
                .collect();
            let relayed: Vec<String> = st
                .conns
                .iter()
                .filter(|(_, c)| {
                    let paths = c.paths();
                    let selected = paths.iter().find(|p| p.is_selected());
                    selected.is_some_and(|p| p.is_relay())
                })
                .map(|(id, _)| id.clone())
                .collect();
            (stale, st.conns.len(), relayed)
        };
        for id in stale {
            self.drop_alias(&id);
        }
        if let Ok(mut a) = aliases().write() {
            let set: HashSet<SocketAddrV4> = relayed
                .iter()
                .filter_map(|id| a.by_id.get(id).copied())
                .collect();
            a.relayed = set;
        }
        if let Ok(mut s) = self.status.write() {
            s.iroh_peers = live as u32;
            s.iroh_relayed = relayed.len() as u32;
            s.iroh_relay =
                self.relay.running() && self.state.lock().is_ok_and(|st| st.own_relay.is_some());
        }
    }

    /// Is this PC reachable from the Internet? Then it becomes a relay and
    /// announces itself. Then surveys the announced relays. True if at least one
    /// relay is known.
    async fn refresh_relays(self: &Arc<Self>) -> bool {
        if !self.relays_allowed {
            return false;
        }
        let forced = crate::relay::active();
        let reachable = self
            .status
            .read()
            .is_ok_and(|s| s.state == "connecte" && !s.firewalled);
        let dht = self.dht.clone();
        let public =
            tokio::task::spawn_blocking(move || dht.info().public_address().map(|a| *a.ip()))
                .await
                .ok()
                .flatten();
        let mut own = None;
        if forced || reachable {
            if let Some(ip) = public.filter(|ip| veldra_core::network::is_public_ipv4(*ip)) {
                let qad = SocketAddr::V4(SocketAddrV4::new(
                    crate::vpn::bind_ip().unwrap_or(Ipv4Addr::UNSPECIFIED),
                    self.listing_port.saturating_add(relay::QAD_OFFSET),
                ));
                match self.relay.start(Some(qad)).await {
                    Ok(()) => own = relay::url_for(SocketAddrV4::new(ip, self.listing_port)),
                    Err(e) => eprintln!("relais Iroh impossible : {e:#}"),
                }
            }
        }
        let port = self.listing_port;
        let dht = self.dht.clone();
        let announce = own.is_some();
        let key = self.rendezvous_key.clone();
        let found = tokio::task::spawn_blocking(move || {
            if announce {
                relay::announce(&dht, port, &key);
            }
            relay::discover(&dht, port, &key)
        })
        .await
        .unwrap_or_default();
        let now = now();
        let Ok(mut st) = self.state.lock() else {
            return false;
        };
        if own.is_some() && st.own_relay != own {
            eprintln!(
                "Iroh: this PC is a relay ({})",
                own.as_ref().map(|u| u.to_string()).unwrap_or_default()
            );
        }
        st.own_relay = own.clone();
        if let Some(own) = &own {
            st.dir.add_relay(own.as_ref(), now);
        }
        for addr in found {
            if let Some(url) = relay::url_for(addr) {
                st.dir.add_relay(url.as_ref(), now);
            }
        }
        !st.dir.relays(now).is_empty()
    }

    /// Puts the known relays into Iroh (its own first), at most 8.
    async fn sync_relay_map(&self) {
        if !self.relays_allowed {
            return;
        }
        let (wanted, current) = {
            let Ok(st) = self.state.lock() else {
                return;
            };
            // Its own relay, Iroh reaches it through the loopback: through
            // the public IP, the router would have to send its own packets
            // back inside, which many do not do (or badly).
            let mut wanted: Vec<RelayUrl> = st
                .own_relay
                .as_ref()
                .and_then(|_| self.own_local_relay())
                .into_iter()
                .collect();
            for raw in st.dir.relays(now()) {
                if let Some(url) = relay::parse_url(&raw, self.allow_local) {
                    if Some(&url) != st.own_relay.as_ref() && !wanted.contains(&url) {
                        wanted.push(url);
                    }
                }
            }
            wanted.truncate(MAX_RELAYS_IN_MAP);
            (wanted, st.in_map.clone())
        };
        for url in current.iter().filter(|u| !wanted.contains(u)) {
            self.endpoint.remove_relay(url).await;
        }
        for url in wanted.iter().filter(|u| !current.contains(u)) {
            self.endpoint
                .insert_relay(url.clone(), Arc::new(relay::config_for(url.clone())))
                .await;
        }
        if let Ok(mut st) = self.state.lock() {
            st.in_map = wanted;
        }
    }
}

async fn accept_loop(q: Arc<Quic>) {
    while let Some(incoming) = q.endpoint.accept().await {
        let q = q.clone();
        tokio::spawn(async move {
            if let Ok(conn) = incoming.await {
                q.adopt(conn, None).await;
            }
        });
    }
}

async fn round_loop(q: Arc<Quic>) {
    let started = now();
    let mut next_relays = 0;
    tokio::time::sleep(FIRST_ROUND_AFTER).await;
    loop {
        let t = std::time::Instant::now();
        q.round(started, &mut next_relays).await;
        debug(format_args!("tour fini en {} ms", t.elapsed().as_millis()));
        tokio::time::sleep(ROUND).await;
    }
}

/// Waits for the tasks of a step, at most [`PHASE`], then drops the
/// laggards (a peer that does not answer does not block the rounds).
async fn finish(tasks: &mut tokio::task::JoinSet<()>) {
    let all = async { while tasks.join_next().await.is_some() {} };
    if tokio::time::timeout(PHASE, all).await.is_err() {
        debug(format_args!(
            "step too long, {} tasks dropped",
            tasks.len()
        ));
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
}

/// Marks "connection in progress"; clears it even if the attempt is dropped.
struct Connecting<'a> {
    q: &'a Quic,
    id: String,
}

impl Drop for Connecting<'_> {
    fn drop(&mut self) {
        if let Ok(mut st) = self.q.state.lock() {
            st.connecting.remove(&self.id);
        }
    }
}

/// Public route `/v1/iroh` of the listing server: its card and what we
/// know of the network (GET), or the card of a peer reached through Iroh (POST).
pub fn handle(request: tiny_http::Request) -> Option<tiny_http::Request> {
    let path = request.url().split('?').next().unwrap_or_default();
    if path != "/v1/iroh" {
        return Some(request);
    }
    let Some(q) = QUIC.get() else {
        let _ = request.respond(tiny_http::Response::from_string("{}").with_status_code(404));
        return None;
    };
    let origin = front::origin(request.remote_addr());
    let json =
        tiny_http::Header::from_bytes("Content-Type", "application/json").expect("valid header");
    match request.method() {
        tiny_http::Method::Get => {
            let body = serde_json::to_string(&q.listing_for(origin)).unwrap_or_default();
            let _ = request.respond(tiny_http::Response::from_string(body).with_header(json));
        }
        tiny_http::Method::Post => {
            let mut request = request;
            let ok = match origin {
                // Only a card that came through Iroh is safe: its identifier
                // was proven by the handshake.
                Some(Origin::Iroh(id)) => {
                    let mut raw = Vec::new();
                    let _ = std::io::Read::read_to_end(
                        &mut std::io::Read::take(request.as_reader(), 64 * 1024),
                        &mut raw,
                    );
                    match serde_json::from_slice::<Card>(&raw)
                        .ok()
                        .and_then(|c| c.sanitized(true, q.allow_local))
                    {
                        Some(card) if card.id == hex::encode(id) => {
                            if let Ok(mut st) = q.state.lock() {
                                st.dir.verified(&card.id.clone(), Some(card), now());
                            }
                            true
                        }
                        _ => false,
                    }
                }
                _ => false,
            };
            let code = if ok { 200 } else { 400 };
            let _ = request.respond(
                tiny_http::Response::from_string("{}")
                    .with_status_code(code)
                    .with_header(json),
            );
        }
        _ => {
            let _ = request.respond(tiny_http::Response::from_string("{}").with_status_code(405));
        }
    }
    None
}

/// Iroh key of this service (created at first launch, never transmitted).
fn load_or_create_key(path: &Path) -> std::io::Result<SecretKey> {
    if let Ok(raw) = std::fs::read(path) {
        if let Ok(bytes) = <[u8; 32]>::try_from(raw.as_slice()) {
            return Ok(SecretKey::from_bytes(&bytes));
        }
    }
    let key = SecretKey::generate();
    veldra_core::fsutil::write_private(path, &key.to_bytes())?;
    Ok(key)
}
