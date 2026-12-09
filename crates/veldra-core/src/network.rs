//! Réglages réseau (Réglages > Réseau) : ouverture des ports par la box.
//!
//! En mode automatique, le service demande à la box d'ouvrir ses ports par
//! UPnP. En mode manuel, l'utilisateur les redirige lui-même vers son PC :
//! les ports sont donc fixes et réglables.

use serde::{Deserialize, Serialize};

pub const DEFAULT_LISTING_PORT: u16 = 47_812;
pub const DEFAULT_TORRENT_PORT: u16 = 47_813;
pub const DEFAULT_DHT_PORT: u16 = 47_814;
/// Port TCP où les télés du réseau local lisent les vidéos envoyées (DLNA).
pub const CAST_PORT: u16 = 47_816;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// Vrai : ouverture automatique par UPnP ; faux : redirection manuelle.
    /// Désactivé par défaut : demander à la box d'ouvrir des ports vers ce
    /// PC est un choix que l'utilisateur fait lui-même (Réglages › Réseau).
    pub upnp: bool,
    /// Torrents (TCP).
    pub torrent_port: u16,
    /// Échange de fiches avec les autres Veldra (TCP).
    #[serde(rename = "fiche_port")]
    pub listing_port: u16,
    /// Nœud DHT (UDP).
    pub dht_port: u16,
    /// Carte réseau du VPN par laquelle tout doit passer ; vide : aucune.
    /// Si elle disparaît, le service coupe son trafic au lieu de passer par
    /// la connexion normale.
    pub vpn_interface: String,
    /// Mot de réseau (facultatif). Vide : le point de rendez-vous DHT du
    /// jour se calcule depuis le seul code source, public et identique pour
    /// tout le monde — n'importe qui peut donc l'interroger et obtenir la
    /// liste de tous les utilisateurs actifs ce jour-là. Avec un mot connu
    /// seulement des personnes de confiance, le rendez-vous devient
    /// introuvable sans lui ; ce PC ne rejoint alors plus le réseau public.
    pub rendezvous_key: String,
    /// Avec un VPN choisi : demander au VPN un port ouvert (NAT-PMP, Proton
    /// VPN…) et suivre ses changements. Le moteur torrent écoute alors sur
    /// ce port à la place de `torrent_port`.
    pub vpn_port_forward: bool,
    /// Passerelle NAT-PMP du VPN ; vide : la première adresse du réseau du
    /// VPN (10.2.0.1 chez Proton VPN pour l'adresse 10.2.0.2).
    pub vpn_gateway: String,
}

impl Default for NetworkSettings {
    fn default() -> Self {
        Self {
            upnp: false,
            torrent_port: DEFAULT_TORRENT_PORT,
            listing_port: DEFAULT_LISTING_PORT,
            dht_port: DEFAULT_DHT_PORT,
            vpn_interface: String::new(),
            rendezvous_key: String::new(),
            vpn_port_forward: true,
            vpn_gateway: String::new(),
        }
    }
}

impl NetworkSettings {
    /// Ports hors de 1024–65535, pris par l'API locale ou en double :
    /// retour aux valeurs par défaut.
    pub fn sanitized(mut self) -> Self {
        let d = Self::default();
        let ok = |p: u16| p >= 1024 && p != crate::local_api::PORT;
        if !ok(self.torrent_port) {
            self.torrent_port = d.torrent_port;
        }
        if !ok(self.listing_port) {
            self.listing_port = d.listing_port;
        }
        if !ok(self.dht_port) {
            self.dht_port = d.dht_port;
        }
        self.vpn_interface = self
            .vpn_interface
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        self.rendezvous_key = self
            .rendezvous_key
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(128)
            .collect();
        // Une adresse IPv4 privée seulement (la passerelle est dans le VPN).
        self.vpn_gateway = match self.vpn_gateway.trim().parse::<std::net::Ipv4Addr>() {
            Ok(ip) if !is_public_ipv4(ip) && !ip.is_unspecified() && !ip.is_loopback() => {
                ip.to_string()
            }
            _ => String::new(),
        };
        // Le DHT est en UDP : il peut partager un numéro avec un port TCP.
        if self.torrent_port == self.listing_port {
            self.torrent_port = d.torrent_port;
            self.listing_port = d.listing_port;
        }
        self
    }

    /// Vrai si un port a changé : le service doit redémarrer pour l'appliquer.
    pub fn ports_differ(&self, other: &Self) -> bool {
        (self.torrent_port, self.listing_port, self.dht_port)
            != (other.torrent_port, other.listing_port, other.dht_port)
            || self.vpn_interface != other.vpn_interface
            || self.rendezvous_key != other.rendezvous_key
            || self.vpn_port_forward != other.vpn_port_forward
            || self.vpn_gateway != other.vpn_gateway
    }
}

/// Adresse de la box (passerelle par défaut), lue dans la table de routage.
#[cfg(target_os = "linux")]
pub fn default_gateway() -> Option<std::net::Ipv4Addr> {
    let table = std::fs::read_to_string("/proc/net/route").ok()?;
    parse_route_table(&table)
}

#[cfg(not(target_os = "linux"))]
pub fn default_gateway() -> Option<std::net::Ipv4Addr> {
    None
}

/// `/proc/net/route` : la route de destination 00000000 donne la passerelle,
/// en hexadécimal petit-boutiste.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn parse_route_table(table: &str) -> Option<std::net::Ipv4Addr> {
    table.lines().skip(1).find_map(|line| {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.get(1) != Some(&"00000000") {
            return None;
        }
        let raw = u32::from_str_radix(cols.get(2)?, 16).ok()?;
        let ip = std::net::Ipv4Addr::from(raw.to_le_bytes());
        (!ip.is_unspecified()).then_some(ip)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_gateway() {
        let table = "Iface\tDestination\tGateway \tFlags\n\
                     enp3s0\t0001A8C0\t00000000\t0001\n\
                     enp3s0\t00000000\tFE01A8C0\t0003\n";
        assert_eq!(
            parse_route_table(table),
            Some(std::net::Ipv4Addr::new(192, 168, 1, 254))
        );
        assert_eq!(parse_route_table("Iface\n"), None);
    }

    #[test]
    fn invalid_ports_corrected() {
        let n = NetworkSettings {
            torrent_port: 80,
            listing_port: 47_811,
            dht_port: 50_000,
            upnp: false,
            ..Default::default()
        }
        .sanitized();
        assert_eq!(
            (n.torrent_port, n.listing_port, n.dht_port),
            (DEFAULT_TORRENT_PORT, DEFAULT_LISTING_PORT, 50_000)
        );
        let n = NetworkSettings {
            torrent_port: 50_001,
            listing_port: 50_001,
            ..Default::default()
        }
        .sanitized();
        assert_ne!(n.torrent_port, n.listing_port);
    }

    #[test]
    fn vpn_gateway_private_only() {
        let gw = |g: &str| {
            NetworkSettings {
                vpn_gateway: g.into(),
                ..Default::default()
            }
            .sanitized()
            .vpn_gateway
        };
        assert_eq!(gw(" 10.2.0.1 "), "10.2.0.1");
        assert_eq!(gw("8.8.8.8"), "");
        assert_eq!(gw("127.0.0.1"), "");
        assert_eq!(gw("pas une adresse"), "");
        assert!(NetworkSettings::default().vpn_port_forward);
    }
}

/// Adresse joignable sur Internet : ni locale, ni privée, ni réservée.
/// Le service refuse d'appeler toute autre adresse reçue du réseau (un pair du
/// DHT, une source proposée), pour qu'on ne puisse pas lui faire interroger
/// la box, un autre appareil du réseau local ou le PC lui-même.
pub fn is_public_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => is_public_ipv4(v4),
        std::net::IpAddr::V6(v6) => is_public_ipv6(v6),
    }
}

pub fn is_public_ipv4(ip: std::net::Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_multicast()
        || a == 0
        // Partagée par les opérateurs (CGNAT), 100.64.0.0/10.
        || (a == 100 && (64..128).contains(&b))
        // Protocoles IETF 192.0.0.0/24, tests de performance 198.18.0.0/15.
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        // Réservée pour plus tard, 240.0.0.0/4.
        || a >= 240)
}

pub fn is_public_ipv6(ip: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let [first, second, ..] = ip.segments();
    // Seules les adresses mondiales 2000::/3 sont publiques : le reste
    // (::/8 dont les anciennes adresses « compatibles IPv4 » comme
    // ::127.0.0.1, fc00::/7, fe80::/10, multicast…) reste refusé.
    (first & 0xe000) == 0x2000
        // Documentation 2001:db8::/32, Teredo 2001::/32 (cache une adresse
        // IPv4), 6to4 2002::/16 (idem).
        && !(first == 0x2001 && (second == 0x0db8 || second == 0))
        && first != 0x2002
}

#[cfg(test)]
mod public_ip_tests {
    use super::*;

    #[test]
    fn addresses_refused() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.0.10",
            "169.254.1.1",
            "0.0.0.0",
            "100.64.0.1",
            "255.255.255.255",
            "224.0.0.1",
            "198.18.0.1",
            "240.0.0.1",
            "::1",
            "fe80::1",
            "fd00::1",
            "::ffff:192.168.1.1",
            "2001:db8::1",
            "::127.0.0.1",
            "::c0a8:101",
            "2001:0:4136:e378::1",
            "2002:c0a8:101::1",
            "64:ff9b::7f00:1",
            "fec0::1",
            "ff02::1",
        ] {
            assert!(!is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn public_addresses() {
        for ip in [
            "1.1.1.1",
            "8.8.8.8",
            "100.128.0.1",
            "2a00:1450::1",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(is_public_ip(ip.parse().unwrap()), "{ip}");
        }
    }
}
