//! Local Torznab API: Prowlarr, Sonarr, Radarr… can use Veldra
//! Mesh as an indexer and search the listings catalogue.
//!
//! - Address: `http://<local IP of the PC>:47811/torznab/api` (the port of
//!   the local API, which listens on all cards). Prowlarr describes it in
//!   two pieces: URL `http://192.168.1.20:47811/torznab`, path `/api`.
//!   A Prowlarr in Docker cannot use 127.0.0.1: that is the
//!   container itself.
//! - Key specific to Torznab (`apikey=`), shown in Settings › Torznab,
//!   distinct from the application token: it only gives access to the
//!   search, never to the rest of the local API.
//! - Local network (Prowlarr in Docker, on a NAS): open by default,
//!   switch in the Settings. Only private addresses (router,
//!   Docker, Tailscale) are accepted, with the key; the rest of the local
//!   API refuses everything that does not come from 127.0.0.1 (see `api.rs`).
//!   The old reserved port `LAN_PORT` (47818) still answers, for
//!   Prowlarr instances already set up on it.
//! - Same rules as the catalogue: hidden listings (hidden sharers,
//!   X content if hidden) and dead torrents excluded, listings without a magnet
//!   link never returned. Nothing is sent to the other Veldra instances, except the
//!   query itself when the catalogue finds too little (like the
//!   "Search other Veldra instances" button).

mod search;
mod titles;
mod xml;

use std::net::{IpAddr, Ipv4Addr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tiny_http::{Header, Request, Response, Server};
use veldra_core::settings::Settings;

use crate::catalogue::{Catalogue, Readers};
use crate::peers::PeerList;

pub use search::Ask;

/// Path of the Torznab API, on the local API as on the local network.
pub const PATH: &str = "/torznab/api";
/// Old port of the local network Torznab server, kept for Prowlarr instances
/// already set up on it. The displayed address now uses port 47811.
pub const LAN_PORT: u16 = 47_818;
const CONFIG_FILE: &str = "torznab.json";

/// What the search needs.
#[derive(Clone)]
pub struct Context {
    pub readers: Readers,
    pub catalogue: Arc<Mutex<Catalogue>>,
    pub settings: Arc<RwLock<Settings>>,
    pub peers: PeerList,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Config {
    key: String,
    #[serde(default)]
    lan: bool,
    /// Settings version: before 2, the local network was closed by
    /// default, and Prowlarr in Docker never found Veldra.
    #[serde(default)]
    version: u8,
}

const CONFIG_VERSION: u8 = 2;

pub struct Torznab {
    path: PathBuf,
    config: RwLock<Config>,
    /// Local network server, when it is open.
    lan: Mutex<Option<Arc<Server>>>,
    /// Why the local network server could not open.
    lan_error: Mutex<Option<String>>,
    ctx: Context,
}

impl Torznab {
    /// Reads the configuration (or creates a key on first launch) and opens
    /// the local network server if it was chosen.
    pub fn start(dir: &Path, ctx: Context) -> Arc<Self> {
        let path = dir.join(CONFIG_FILE);
        let mut config: Config = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        let fresh = !valid_key(&config.key);
        if fresh {
            config.key = new_key();
        }
        let migrated = config.version < CONFIG_VERSION;
        if migrated {
            config.lan = true;
            config.version = CONFIG_VERSION;
        }
        let me = Arc::new(Self {
            path,
            config: RwLock::new(config.clone()),
            lan: Mutex::default(),
            lan_error: Mutex::default(),
            ctx,
        });
        if fresh || migrated {
            let _ = me.save(&config);
        }
        if config.lan {
            me.open_lan();
        }
        me
    }

    /// True if a Torznab request coming from this address (other than this PC)
    /// can be served: local network open and private address.
    pub fn accepts(&self, ip: IpAddr) -> bool {
        self.config.read().is_ok_and(|c| c.lan) && is_local(ip)
    }

    /// True if this address (path and query) is that of the Torznab API.
    pub fn handles(url: &str) -> bool {
        let path = url.split_once('?').map_or(url, |(p, _)| p);
        path.trim_end_matches('/') == PATH
    }

    /// Answers a Torznab request (key verified here).
    pub fn answer(&self, request: Request) {
        let url = request.url().to_owned();
        let query = url.split_once('?').map_or("", |(_, q)| q);
        let ask = Ask::parse(query);
        let key = self
            .config
            .read()
            .map(|c| c.key.clone())
            .unwrap_or_default();
        let (body, mime) = if !constant_time_eq(&ask.apikey, &key) {
            (xml::error(100, "Clé d'API incorrecte."), xml::XML)
        } else {
            match ask.t.as_str() {
                "caps" => (xml::caps(), xml::XML),
                "" => (xml::error(200, "Paramètre t manquant."), xml::XML),
                t if search::Kind::parse(t).is_none() => {
                    (xml::error(202, "Fonction non prise en charge."), xml::XML)
                }
                _ => match search::run(&self.ctx, &ask) {
                    Ok(found) => (xml::results(&found, ask.offset), xml::RSS),
                    Err(e) => (xml::error(900, &e), xml::XML),
                },
            }
        };
        let _ = request.respond(
            Response::from_string(body)
                .with_header(header("Content-Type", mime))
                .with_header(header("X-Content-Type-Options", "nosniff")),
        );
    }

    /// State shown in Settings › Torznab.
    pub fn state(&self) -> Value {
        let config = self.config.read().map(|c| c.clone()).unwrap_or_default();
        let open = self.lan.lock().is_ok_and(|l| l.is_some());
        let local_url = format!("http://127.0.0.1:{}/torznab", veldra_core::local_api::PORT);
        // Addresses where the local network server answers (or will answer once
        // open): the first is the one to give to Prowlarr. 127.0.0.1 only
        // works for a Prowlarr installed directly on this PC: in
        // Docker or on a NAS, "127.0.0.1" means the container itself.
        let port = veldra_core::local_api::PORT;
        let lan_urls: Vec<String> = private_ips()
            .into_iter()
            .map(|ip| format!("http://{ip}:{port}/torznab"))
            .collect();
        let url = match lan_urls.first() {
            Some(first) if config.lan => first.clone(),
            _ => local_url.clone(),
        };
        json!({
            "key": config.key,
            "url": url,
            "local_url": local_url,
            "local_port": veldra_core::local_api::PORT,
            "api_path": "/api",
            "lan": config.lan,
            // Port 47811 always listens on all cards: access
            // is open as soon as the switch is. `old_port_open`: the
            // old port 47818.
            "lan_open": config.lan,
            "old_port_open": open,
            "lan_port": port,
            "lan_urls": lan_urls,
            // The old port 47818 failing to open bothers nobody anymore:
            // we no longer show it as an error.
            "lan_error": Value::Null,
            "old_port_error": self.lan_error.lock().ok().and_then(|e| e.clone()),
        })
    }

    /// New key: the old one stops working immediately.
    pub fn renew_key(&self) -> Result<Value, String> {
        let mut config = self.config.read().map_err(|e| e.to_string())?.clone();
        config.key = new_key();
        self.save(&config).map_err(|e| e.to_string())?;
        if let Ok(mut c) = self.config.write() {
            *c = config;
        }
        Ok(self.state())
    }

    /// Opens or closes access from the local network.
    pub fn set_lan(self: &Arc<Self>, on: bool) -> Result<Value, String> {
        let mut config = self.config.read().map_err(|e| e.to_string())?.clone();
        config.lan = on;
        self.save(&config).map_err(|e| e.to_string())?;
        if let Ok(mut c) = self.config.write() {
            *c = config;
        }
        if on {
            self.open_lan();
        } else {
            self.close_lan();
        }
        Ok(self.state())
    }

    fn save(&self, config: &Config) -> std::io::Result<()> {
        let bytes = serde_json::to_vec_pretty(config).map_err(std::io::Error::other)?;
        veldra_core::fsutil::write_private(&self.path, &bytes)
    }

    fn open_lan(self: &Arc<Self>) {
        let Ok(mut slot) = self.lan.lock() else {
            return;
        };
        if slot.is_some() {
            return;
        }
        let address = SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, LAN_PORT);
        match Server::http(address) {
            Ok(server) => {
                let server = Arc::new(server);
                *slot = Some(server.clone());
                if let Ok(mut e) = self.lan_error.lock() {
                    *e = None;
                }
                // The thread does not keep the service alive: it stops when
                // the server is closed (`close_lan`).
                let me = Arc::downgrade(self);
                let _ = std::thread::Builder::new()
                    .name("torznab-lan".into())
                    .spawn(move || serve_lan(&server, &me));
            }
            Err(e) => {
                if let Ok(mut slot) = self.lan_error.lock() {
                    *slot = Some(format!("Port {LAN_PORT} indisponible ({e})."));
                }
            }
        }
    }

    fn close_lan(&self) {
        if let Some(server) = self.lan.lock().ok().and_then(|mut l| l.take()) {
            server.unblock();
        }
    }
}

/// Local network server: only the Torznab search, only for
/// private addresses. Requests are handled one by one: it is an
/// indexer, not a site.
fn serve_lan(server: &Server, me: &std::sync::Weak<Torznab>) {
    while let Ok(request) = server.recv() {
        let Some(torznab) = me.upgrade() else {
            return;
        };
        let allowed = request.remote_addr().is_some_and(|a| is_local(a.ip()));
        if !allowed {
            let _ = request.respond(Response::empty(403));
        } else if !Torznab::handles(request.url()) {
            let _ = request.respond(Response::empty(404));
        } else {
            torznab.answer(request);
        }
    }
}

/// IPv4 addresses of this machine reachable by the local network server,
/// the most useful first: router network card (192.168.x.x…), then
/// Tailscale, then virtual bridges (Docker, virtual machines, WSL), whose
/// address is only useful to this PC's containers.
fn private_ips() -> Vec<Ipv4Addr> {
    use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
    let mut ips: Vec<(u8, Ipv4Addr)> = NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|card| {
            let virtual_card = is_virtual_card(&card.name);
            card.addr.into_iter().filter_map(move |a| match a {
                Addr::V4(v4) => Some((virtual_card, v4.ip)),
                Addr::V6(_) => None,
            })
        })
        .filter(|(_, ip)| is_local(IpAddr::V4(*ip)) && !ip.is_loopback() && !ip.is_link_local())
        .map(|(virtual_card, ip)| (rank(ip, virtual_card), ip))
        .collect();
    ips.sort();
    let mut ips: Vec<Ipv4Addr> = ips.into_iter().map(|(_, ip)| ip).collect();
    ips.dedup();
    ips
}

/// Display order: 0 router network, 1 Tailscale, 2 virtual bridge.
fn rank(ip: Ipv4Addr, virtual_card: bool) -> u8 {
    if is_tailscale(ip) {
        1
    } else if virtual_card || is_docker_default(ip) {
        2
    } else {
        0
    }
}

/// Virtual network cards: Docker, Podman, libvirt, LXC, WSL/Hyper-V…
fn is_virtual_card(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    const PREFIXES: [&str; 8] = [
        "br-", "veth", "virbr", "vmnet", "vboxnet", "lxc", "lxd", "cni",
    ];
    const ANYWHERE: [&str; 8] = [
        "docker",
        "podman",
        "flannel",
        "vethernet",
        "wsl",
        "hyper-v",
        "virtualbox",
        "vmware",
    ];
    PREFIXES.iter().any(|p| name.starts_with(p)) || ANYWHERE.iter().any(|p| name.contains(p))
}

/// 172.17.0.0/16: default Docker network.
fn is_docker_default(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 172 && b == 17
}

fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Local network addresses (router, private VPN of the Tailscale type) or of this PC.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // 100.64.0.0/10: Tailscale addresses and private networks of this type.
                || is_tailscale(v4)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_local(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name, value).expect("valid header")
}

fn new_key() -> String {
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    hex::encode(bytes)
}

fn valid_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit())
}

fn constant_time_eq(a: &str, b: &str) -> bool {
    !b.is_empty()
        && a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_its_address() {
        assert!(Torznab::handles("/torznab/api?t=caps&apikey=x"));
        assert!(Torznab::handles("/torznab/api"));
        assert!(Torznab::handles("/torznab/api/?t=caps"));
        assert!(!Torznab::handles("/torznab/apix"));
        assert!(!Torznab::handles("/v1/catalogue/search"));
    }

    #[test]
    fn local_network_only() {
        let ok = |s: &str| is_local(s.parse().unwrap());
        assert!(ok("127.0.0.1"));
        assert!(ok("192.168.1.20"));
        assert!(ok("10.0.0.5"));
        assert!(ok("172.16.3.4"));
        assert!(ok("100.101.102.103"));
        assert!(ok("::ffff:192.168.1.2"));
        assert!(ok("fd7a:115c:a1e0::1"));
        assert!(!ok("8.8.8.8"));
        assert!(!ok("100.128.0.1"));
        assert!(!ok("2a01:cb00::1"));
        assert!(!ok("::ffff:1.2.3.4"));
    }

    #[test]
    fn tailscale_recognized() {
        assert!(is_tailscale(Ipv4Addr::new(100, 87, 41, 12)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 2)));
        for ip in private_ips() {
            assert!(is_local(IpAddr::V4(ip)) && !ip.is_loopback());
        }
    }

    #[test]
    fn home_router_network_before_docker() {
        let box_ip = Ipv4Addr::new(192, 168, 1, 41);
        let docker = Ipv4Addr::new(172, 17, 0, 1);
        let tailscale = Ipv4Addr::new(100, 87, 41, 12);
        assert!(rank(box_ip, false) < rank(tailscale, false));
        assert!(rank(tailscale, false) < rank(docker, false));
        assert!(rank(Ipv4Addr::new(172, 18, 0, 1), true) > rank(box_ip, false));
        assert!(is_virtual_card("docker0"));
        assert!(is_virtual_card("br-3f2a9c"));
        assert!(is_virtual_card("vEthernet (WSL)"));
        assert!(is_virtual_card("virbr0"));
        assert!(!is_virtual_card("enp3s0"));
        assert!(!is_virtual_card("wlan0"));
        assert!(!is_virtual_card("Ethernet"));
        assert!(!is_virtual_card("Wi-Fi"));
    }

    #[test]
    fn empty_or_wrong_key_refused() {
        assert!(!constant_time_eq("", ""));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(constant_time_eq("abc", "abc"));
        assert!(valid_key(&new_key()));
    }
}
