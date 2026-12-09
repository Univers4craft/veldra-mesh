//! API Torznab locale : Prowlarr, Sonarr, Radarr… peuvent utiliser Veldra
//! Mesh comme indexeur et chercher dans le catalogue de fiches.
//!
//! - Adresse : `http://<IP locale du PC>:47811/torznab/api` (le port de
//!   l'API locale, qui écoute sur toutes les cartes). Prowlarr la décrit en
//!   deux morceaux : URL `http://192.168.1.20:47811/torznab`, chemin `/api`.
//!   Un Prowlarr dans Docker ne peut pas utiliser 127.0.0.1 : c'est le
//!   conteneur lui-même.
//! - Clé propre à Torznab (`apikey=`), affichée dans Réglages › Torznab,
//!   distincte du jeton de l'application : elle ne donne accès qu'à la
//!   recherche, jamais au reste de l'API locale.
//! - Réseau local (Prowlarr dans Docker, sur un NAS) : ouvert par défaut,
//!   interrupteur dans les Réglages. Seules les adresses privées (box,
//!   Docker, Tailscale) sont acceptées, avec la clé ; le reste de l'API
//!   locale refuse tout ce qui ne vient pas de 127.0.0.1 (voir `api.rs`).
//!   L'ancien port réservé `LAN_PORT` (47818) répond encore, pour les
//!   Prowlarr déjà réglés dessus.
//! - Mêmes règles que le catalogue : fiches masquées (partageurs masqués,
//!   contenu X si masqué) et torrents morts exclus, fiches sans lien
//!   magnet jamais rendues. Rien n'est envoyé aux autres Veldra, sauf la
//!   question elle-même quand le catalogue trouve trop peu (comme le bouton
//!   « Chercher chez les autres Veldra »).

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

/// Chemin de l'API Torznab, sur l'API locale comme sur le réseau local.
pub const PATH: &str = "/torznab/api";
/// Ancien port du serveur Torznab du réseau local, gardé pour les Prowlarr
/// déjà réglés dessus. L'adresse affichée utilise désormais le port 47811.
pub const LAN_PORT: u16 = 47_818;
const CONFIG_FILE: &str = "torznab.json";

/// Ce dont la recherche a besoin.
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
    /// Version des réglages : avant la 2, le réseau local était fermé par
    /// défaut, et Prowlarr dans Docker ne trouvait jamais Veldra.
    #[serde(default)]
    version: u8,
}

const CONFIG_VERSION: u8 = 2;

pub struct Torznab {
    path: PathBuf,
    config: RwLock<Config>,
    /// Serveur du réseau local, quand il est ouvert.
    lan: Mutex<Option<Arc<Server>>>,
    /// Pourquoi le serveur du réseau local n'a pas pu s'ouvrir.
    lan_error: Mutex<Option<String>>,
    ctx: Context,
}

impl Torznab {
    /// Lit la configuration (ou crée une clé au premier lancement) et ouvre
    /// le serveur du réseau local s'il a été choisi.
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

    /// Vrai si une demande Torznab venue de cette adresse (autre que ce PC)
    /// peut être servie : réseau local ouvert et adresse privée.
    pub fn accepts(&self, ip: IpAddr) -> bool {
        self.config.read().is_ok_and(|c| c.lan) && is_local(ip)
    }

    /// Vrai si cette adresse (chemin et requête) est celle de l'API Torznab.
    pub fn handles(url: &str) -> bool {
        let path = url.split_once('?').map_or(url, |(p, _)| p);
        path.trim_end_matches('/') == PATH
    }

    /// Répond à une demande Torznab (clé vérifiée ici).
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

    /// État affiché dans Réglages › Torznab.
    pub fn state(&self) -> Value {
        let config = self.config.read().map(|c| c.clone()).unwrap_or_default();
        let open = self.lan.lock().is_ok_and(|l| l.is_some());
        let local_url = format!("http://127.0.0.1:{}/torznab", veldra_core::local_api::PORT);
        // Adresses où le serveur du réseau local répond (ou répondra une fois
        // ouvert) : la première est celle à donner à Prowlarr. 127.0.0.1 ne
        // marche que pour un Prowlarr installé directement sur ce PC : dans
        // Docker ou sur un NAS, « 127.0.0.1 » désigne le conteneur lui-même.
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
            // Le port 47811 écoute toujours sur toutes les cartes : l'accès
            // est ouvert dès que l'interrupteur l'est. `old_port_open` :
            // l'ancien port 47818.
            "lan_open": config.lan,
            "old_port_open": open,
            "lan_port": port,
            "lan_urls": lan_urls,
            // L'ancien port 47818 qui ne s'ouvre pas ne gêne plus personne :
            // on ne l'affiche plus comme une erreur.
            "lan_error": Value::Null,
            "old_port_error": self.lan_error.lock().ok().and_then(|e| e.clone()),
        })
    }

    /// Nouvelle clé : l'ancienne ne marche plus aussitôt.
    pub fn renew_key(&self) -> Result<Value, String> {
        let mut config = self.config.read().map_err(|e| e.to_string())?.clone();
        config.key = new_key();
        self.save(&config).map_err(|e| e.to_string())?;
        if let Ok(mut c) = self.config.write() {
            *c = config;
        }
        Ok(self.state())
    }

    /// Ouvre ou ferme l'accès depuis le réseau local.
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
                // Le fil ne garde pas le service en vie : il s'arrête quand
                // le serveur est fermé (`close_lan`).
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

/// Serveur du réseau local : seulement la recherche Torznab, seulement pour
/// des adresses privées. Les demandes sont traitées une à une : c'est un
/// indexeur, pas un site.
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

/// Adresses IPv4 de cette machine joignables par le serveur du réseau local,
/// la plus utile d'abord : carte du réseau de la box (192.168.x.x…), puis
/// Tailscale, puis les ponts virtuels (Docker, machines virtuelles, WSL), dont
/// l'adresse ne sert qu'aux conteneurs de ce PC.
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

/// Ordre d'affichage : 0 réseau de la box, 1 Tailscale, 2 pont virtuel.
fn rank(ip: Ipv4Addr, virtual_card: bool) -> u8 {
    if is_tailscale(ip) {
        1
    } else if virtual_card || is_docker_default(ip) {
        2
    } else {
        0
    }
}

/// Cartes réseau virtuelles : Docker, Podman, libvirt, LXC, WSL/Hyper-V…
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

/// 172.17.0.0/16 : réseau par défaut de Docker.
fn is_docker_default(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 172 && b == 17
}

fn is_tailscale(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..128).contains(&b)
}

/// Adresses du réseau local (box, VPN privé de type Tailscale) ou de ce PC.
pub fn is_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                // 100.64.0.0/10 : adresses Tailscale et réseaux privés de ce type.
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
    Header::from_bytes(name, value).expect("en-tête valide")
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
