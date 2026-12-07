//! API Torznab locale : Prowlarr, Sonarr, Radarr… peuvent utiliser Veldra
//! Mesh comme indexeur et chercher dans le catalogue de fiches.
//!
//! - Adresse : `http://127.0.0.1:47811/torznab/api` (le port de l'API
//!   locale). Prowlarr la décrit en deux morceaux : URL
//!   `http://127.0.0.1:47811/torznab`, chemin `/api`.
//! - Clé propre à Torznab (`apikey=`), affichée dans Réglages › Torznab,
//!   distincte du jeton de l'application : elle ne donne accès qu'à la
//!   recherche, jamais au reste de l'API locale.
//! - Ouverture au réseau local (Prowlarr sur un NAS) : choix explicite dans
//!   les Réglages. Un second serveur écoute alors sur `LAN_PORT`, ne sert
//!   que la recherche Torznab et refuse toute adresse qui n'est pas privée.
//! - Mêmes règles que le catalogue : fiches masquées (partageurs masqués,
//!   contenu X si masqué) et torrents morts exclus, fiches sans lien
//!   magnet jamais rendues. Rien n'est envoyé aux autres Veldra, sauf la
//!   question elle-même quand le catalogue trouve trop peu (comme le bouton
//!   « Chercher chez les autres Veldra »).

mod search;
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
/// Port du serveur Torznab ouvert au réseau local (quand on l'a choisi).
pub const LAN_PORT: u16 = 47_818;
const CONFIG_FILE: &str = "torznab.json";

/// Ce dont la recherche a besoin.
#[derive(Clone)]
pub struct Context {
    pub readers: Readers,
    pub catalogue: Arc<Mutex<Catalogue>>,
    pub settings: Arc<RwLock<Settings>>,
    pub peers: PeerList,
    pub rt: tokio::runtime::Handle,
}

#[derive(Serialize, Deserialize, Default, Clone)]
struct Config {
    key: String,
    #[serde(default)]
    lan: bool,
}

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
        let me = Arc::new(Self {
            path,
            config: RwLock::new(config.clone()),
            lan: Mutex::default(),
            lan_error: Mutex::default(),
            ctx,
        });
        if fresh {
            let _ = me.save(&config);
        }
        if config.lan {
            me.open_lan();
        }
        me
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
        let lan_urls: Vec<String> = if open {
            private_ips()
                .into_iter()
                .map(|ip| format!("http://{ip}:{LAN_PORT}/torznab"))
                .collect()
        } else {
            Vec::new()
        };
        json!({
            "key": config.key,
            "url": format!("http://127.0.0.1:{}/torznab", veldra_core::local_api::PORT),
            "local_port": veldra_core::local_api::PORT,
            "api_path": "/api",
            "lan": config.lan,
            "lan_open": open,
            "lan_port": LAN_PORT,
            "lan_urls": lan_urls,
            "lan_error": self.lan_error.lock().ok().and_then(|e| e.clone()),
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

/// Adresses IPv4 de cette machine joignables par le serveur du réseau local :
/// réseau privé (box, Docker) et Tailscale (100.64.0.0/10), Tailscale d'abord.
fn private_ips() -> Vec<Ipv4Addr> {
    use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
    let mut ips: Vec<Ipv4Addr> = NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|card| card.addr)
        .filter_map(|a| match a {
            Addr::V4(v4) => Some(v4.ip),
            Addr::V6(_) => None,
        })
        .filter(|ip| is_local(IpAddr::V4(*ip)) && !ip.is_loopback() && !ip.is_link_local())
        .collect();
    ips.sort_by_key(|ip| (!is_tailscale(*ip), *ip));
    ips.dedup();
    ips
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
    fn reconnait_son_adresse() {
        assert!(Torznab::handles("/torznab/api?t=caps&apikey=x"));
        assert!(Torznab::handles("/torznab/api"));
        assert!(Torznab::handles("/torznab/api/?t=caps"));
        assert!(!Torznab::handles("/torznab/apix"));
        assert!(!Torznab::handles("/v1/catalogue/search"));
    }

    #[test]
    fn reseau_local_seulement() {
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
    fn tailscale_reconnu() {
        assert!(is_tailscale(Ipv4Addr::new(100, 87, 41, 12)));
        assert!(!is_tailscale(Ipv4Addr::new(100, 128, 0, 1)));
        assert!(!is_tailscale(Ipv4Addr::new(192, 168, 1, 2)));
        for ip in private_ips() {
            assert!(is_local(IpAddr::V4(ip)) && !ip.is_loopback());
        }
    }

    #[test]
    fn cle_vide_ou_fausse_refusee() {
        assert!(!constant_time_eq("", ""));
        assert!(!constant_time_eq("abc", "abd"));
        assert!(constant_time_eq("abc", "abc"));
        assert!(valid_key(&new_key()));
    }
}
