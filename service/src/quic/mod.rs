//! Couche sociale par Iroh : présences, chat, messages privés, fiches,
//! demandes et mises à jour passent dans des connexions QUIC chiffrées, avec
//! hole punching et relais. Le BitTorrent n'est pas concerné.
//!
//! Le protocole reste celui du serveur de fiches (HTTP), mais il voyage dans
//! des flux QUIC : chaque pair Iroh joint reçoit un « alias », une adresse
//! locale `127.0.0.1:port`. Ce qui s'y connecte part dans un flux QUIC vers
//! ce pair, qui le passe à son serveur de fiches. Tout le reste du service
//! (échanges, messagerie, mises à jour) appelle cet alias comme une adresse
//! de pair ordinaire. Les signatures Ed25519 et le scellement des messages
//! (`seal`) ne changent pas ; Iroh ajoute le chiffrement du transport.
//!
//! Aucun serveur de n0 : les relais sont les Veldra joignables (voir
//! `relay`), trouvés dans le DHT mainline et de proche en proche (voir
//! `directory`). L'ancienne voie HTTP (port 47812) reste ouverte pour les
//! versions qui ne parlent pas encore Iroh ; entre deux versions récentes,
//! Iroh passe d'abord : l'adresse HTTP d'un pair joint par Iroh est retirée
//! de la liste des pairs.

// L'API synchrone de mainline (marquée « dépréciée ») suffit ici, dans
// des tâches bloquantes, comme dans `node`.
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

/// Protocole des flux : le HTTP du serveur de fiches.
pub const ALPN: &[u8] = b"veldra/http/1";
const ROUND: Duration = Duration::from_secs(30);
const FIRST_ROUND_AFTER: Duration = Duration::from_secs(8);
/// Premier relevé des relais : le temps que le DHT sache si ce PC est joignable.
const FIRST_RELAYS_AFTER: u64 = 45;
const RELAYS_EVERY: u64 = 15 * 60;
const RELAYS_RETRY: u64 = 2 * 60;
const ASK_HTTP_EVERY: u64 = 15 * 60;
const GOSSIP_EVERY: u64 = 2 * 60;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
/// Durée maximale d'une étape d'un tour.
const PHASE: Duration = Duration::from_secs(60);
const MAX_CONNS: usize = 96;
const TRIES_PER_ROUND: usize = 16;
const MAX_RELAYS_IN_MAP: usize = 8;
const MAX_LISTING_BYTES: usize = 512 * 1024;

/// Journal détaillé (VELDRA_IROH_DEBUG=1).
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

/// Aliases et adresses HTTP remplacées, lus partout sans attendre.
#[derive(Default)]
struct Aliases {
    by_addr: HashMap<SocketAddrV4, String>,
    by_id: HashMap<String, SocketAddrV4>,
    /// Adresses HTTP de pairs joints par Iroh : on ne les appelle plus.
    covered: HashSet<SocketAddrV4>,
    /// Aliases dont la connexion passe par un relais (box fermée, CGNAT).
    relayed: HashSet<SocketAddrV4>,
}

fn aliases() -> &'static RwLock<Aliases> {
    static A: OnceLock<RwLock<Aliases>> = OnceLock::new();
    A.get_or_init(RwLock::default)
}

/// Vrai si cette adresse est un alias d'un pair Iroh (à appeler comme un pair).
pub fn is_alias(addr: SocketAddrV4) -> bool {
    aliases()
        .read()
        .is_ok_and(|a| a.by_addr.contains_key(&addr))
}

/// Vrai si ce pair HTTP est désormais joint par Iroh.
pub fn covered(addr: SocketAddrV4) -> bool {
    aliases().read().is_ok_and(|a| a.covered.contains(&addr))
}

/// Vrai si ce pair n'est joint qu'à travers un relais Iroh.
pub fn is_relayed(addr: SocketAddrV4) -> bool {
    aliases().read().is_ok_and(|a| a.relayed.contains(&addr))
}

/// Adresse de retour d'une requête venue par Iroh : l'alias de son pair.
pub fn route_of(remote: Option<&SocketAddr>) -> Option<SocketAddrV4> {
    match front::origin(remote)? {
        Origin::Iroh(id) => aliases().read().ok()?.by_id.get(&hex::encode(id)).copied(),
        Origin::Direct(_) => None,
    }
}

/// Provenance d'une requête reçue, pour les quotas : le bloc /24 pour
/// l'ancienne voie HTTP, l'identifiant Iroh (prouvé) pour un pair Iroh.
pub fn provenance(remote: Option<&SocketAddr>) -> String {
    match front::origin(remote) {
        Some(Origin::Iroh(id)) => format!("iroh:{}", hex::encode(id)),
        Some(Origin::Direct(SocketAddr::V4(a))) => crate::messaging::quota::source_of(*a.ip()),
        // Un abonné reçoit tout un /64 : le compter par adresse laisserait
        // passer autant de quotas qu'il en choisit.
        Some(Origin::Direct(SocketAddr::V6(a))) => {
            let s = a.ip().segments();
            format!("{:x}:{:x}:{:x}:{:x}::/64", s[0], s[1], s[2], s[3])
        }
        // Tests : appel direct du serveur, sans porte d'entrée.
        None => match remote {
            Some(SocketAddr::V4(a)) if !a.ip().is_loopback() => {
                crate::messaging::quota::source_of(*a.ip())
            }
            _ => "inconnue".into(),
        },
    }
}

/// Provenance d'un pair qu'on appelle : son identifiant Iroh s'il est joint
/// par Iroh (alias local), sinon le bloc /24 de son adresse.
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

/// Adresse IP par laquelle on joint vraiment ce pair Iroh : celle d'un
/// chemin direct de la connexion (validé par QUIC, donc pas une adresse
/// que le pair aurait choisie). Aucune si la connexion passe par un relais.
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

/// Adresse IP réelle d'un pair de la liste : la sienne pour la voie HTTP,
/// celle du chemin direct Iroh pour un alias.
pub fn ip_of_peer(peer: SocketAddrV4) -> Option<std::net::IpAddr> {
    let id = aliases().read().ok()?.by_addr.get(&peer).cloned();
    match id {
        Some(id) => seen_ip(&id),
        None => Some(std::net::IpAddr::V4(*peer.ip())),
    }
}

/// Adresse IP réelle d'où vient une requête reçue.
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
    /// Faux derrière un VPN : les relais ne passeraient pas par lui.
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
    /// Pairs à qui on a donné sa carte (par connexion).
    told: HashSet<usize>,
    gossiped: HashMap<String, u64>,
}

/// Réglages de démarrage.
pub struct Start {
    pub data_dir: std::path::PathBuf,
    pub listing_port: u16,
    pub internal: SocketAddr,
    pub peers: PeerList,
    pub status: SharedStatus,
    pub dht: mainline::Dht,
    pub relay: Arc<relay::Local>,
    /// Mot de réseau (Réglages › Réseau) : déplace aussi le rendez-vous des
    /// relais. Vide : réseau public.
    pub rendezvous_key: String,
}

/// Démarre Iroh. Sans réseau (VPN coupé) ou en cas d'échec, le service
/// continue avec la seule voie HTTP.
pub fn start(rt: &tokio::runtime::Handle, s: Start) {
    if crate::vpn::is_cut() {
        eprintln!("Iroh : VPN coupé, rien ne part");
        return;
    }
    rt.spawn(async move {
        match Quic::bind(s).await {
            Ok(q) => {
                eprintln!("Iroh : prêt ({})", q.endpoint.id().fmt_short());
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
        // VPN actif : chaque socket UDP d'Iroh, recréations comprises, est
        // lié aussi à la carte du VPN avant d'être ouvert (vpn.rs).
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
        // Port UDP fixe (celui des fiches), pour qu'il puisse être ouvert
        // dans la box ; s'il est pris, un port au hasard.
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

    /// Sa propre carte. Les adresses du réseau local ne sont données qu'aux
    /// pairs du même réseau.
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
        // Un PC relais est joignable depuis Internet : son adresse publique
        // (vue par le DHT) va en tête. Iroh ne la découvre pas toujours seul,
        // car il passerait par son propre relais, donc par l'adresse publique
        // de sa box vue de l'intérieur, que beaucoup de box ne renvoient pas.
        if let Some(public) = self.public_udp() {
            if !card.addrs.contains(&public) {
                card.addrs.insert(0, public);
                card.addrs.truncate(directory::MAX_ADDRS);
            }
        }
        card
    }

    /// Adresse de son propre relais par la boucle locale.
    fn own_local_relay(&self) -> Option<RelayUrl> {
        relay::url_for(SocketAddrV4::new(Ipv4Addr::LOCALHOST, self.listing_port))
    }

    /// Adresse de relais telle que les autres la voient (publique) ↔ telle
    /// que ce PC la rejoint (locale), pour son propre relais seulement.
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

    /// Adresse UDP publique d'Iroh quand ce PC est relais (même IP que son
    /// relais, port UDP de l'endpoint).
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

    /// Réponse à `GET /v1/iroh`.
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

    /// Range une connexion établie (entrante ou sortante) et sert ses flux.
    /// (En boîte : `adopt` → alias → `connect` → `adopt` forme une boucle
    /// de types que le compilateur ne sait pas résoudre seul.)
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

    /// Passe chaque flux reçu au serveur de fiches local.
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
            "liaison avec {} fermée : {}",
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

    /// Connexion vivante vers ce pair, ou nouvelle tentative.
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
                    "échec vers {} : {}",
                    &card.id[..10],
                    match other {
                        Ok(Err(e)) => e.to_string(),
                        _ => "délai dépassé".into(),
                    }
                ));
                if let Ok(mut st) = self.state.lock() {
                    st.dir.failed(&card.id, now());
                }
                None
            }
        }
    }

    /// Ouvre l'alias local de ce pair s'il n'existe pas, et le met dans la
    /// liste des pairs à la place de son adresse HTTP.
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

    /// Retire de la liste des pairs les adresses HTTP de ce pair Iroh.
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

    /// Ferme l'alias d'un pair perdu et rend sa place à son adresse HTTP.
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

    /// Range ce qu'un pair a dit de lui et des autres.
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

    /// Un tour : relais, pairs HTTP à interroger, pistes à joindre, échanges.
    async fn round(self: &Arc<Self>, started: u64, next_relays: &mut u64) {
        let now = now();
        if now >= *next_relays && now.saturating_sub(started) >= FIRST_RELAYS_AFTER {
            // Bornés : un tour ne doit jamais rester bloqué.
            let found = tokio::time::timeout(PHASE, self.refresh_relays())
                .await
                .unwrap_or(false);
            *next_relays = now + if found { RELAYS_EVERY } else { RELAYS_RETRY };
        }
        let _ = tokio::time::timeout(PHASE, self.sync_relay_map()).await;

        // Pairs de l'ancienne voie (rendez-vous DHT, réseau local) : parlent-ils Iroh ?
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

        // Pistes à joindre.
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

        // Échanges avec les pairs joints : sa carte une fois, leurs listes
        // de temps en temps.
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
                                "liste de {} : {} pairs, {} relais",
                                &id[..10],
                                listing.peers.len(),
                                listing.relays.len()
                            ));
                            q.absorb(listing, false);
                        }
                        Err(e) => debug(format_args!("liste de {} : {e:#}", &id[..10])),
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

    /// Ménage et état pour l'interface.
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

    /// Ce PC est-il joignable depuis Internet ? Alors il devient relais et
    /// s'annonce. Puis relève les relais annoncés. Vrai si au moins un
    /// relais est connu.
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
                "Iroh : ce PC est un relais ({})",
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

    /// Met dans Iroh les relais connus (le sien d'abord), au plus 8.
    async fn sync_relay_map(&self) {
        if !self.relays_allowed {
            return;
        }
        let (wanted, current) = {
            let Ok(st) = self.state.lock() else {
                return;
            };
            // Son propre relais, Iroh le rejoint par la boucle locale : par
            // l'IP publique, il faudrait que la box renvoie vers l'intérieur
            // ses propres paquets, ce que beaucoup ne font pas (ou mal).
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

/// Attend les tâches d'une étape, au plus [`PHASE`], puis abandonne les
/// retardataires (un pair qui ne répond pas ne bloque pas les tours).
async fn finish(tasks: &mut tokio::task::JoinSet<()>) {
    let all = async { while tasks.join_next().await.is_some() {} };
    if tokio::time::timeout(PHASE, all).await.is_err() {
        debug(format_args!(
            "étape trop longue, {} tâches abandonnées",
            tasks.len()
        ));
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }
}

/// Marque « connexion en cours » ; l'efface même si la tentative est abandonnée.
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

/// Route publique `/v1/iroh` du serveur de fiches : sa carte et ce qu'on
/// sait du réseau (GET), ou la carte d'un pair joint par Iroh (POST).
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
        tiny_http::Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    match request.method() {
        tiny_http::Method::Get => {
            let body = serde_json::to_string(&q.listing_for(origin)).unwrap_or_default();
            let _ = request.respond(tiny_http::Response::from_string(body).with_header(json));
        }
        tiny_http::Method::Post => {
            let mut request = request;
            let ok = match origin {
                // Seule une carte arrivée par Iroh est sûre : son identifiant
                // a été prouvé par la poignée de main.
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

/// Clé Iroh de ce service (créée au premier lancement, jamais transmise).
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
