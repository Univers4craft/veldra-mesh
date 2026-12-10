//! Network settings (Settings > Network): port opening by the router.
//!
//! In automatic mode, the service asks the router to open its ports through
//! UPnP. In manual mode, the user forwards them to their PC themselves:
//! the ports are therefore fixed and adjustable.

use serde::{Deserialize, Serialize};

pub const DEFAULT_LISTING_PORT: u16 = 47_812;
pub const DEFAULT_TORRENT_PORT: u16 = 47_813;
pub const DEFAULT_DHT_PORT: u16 = 47_814;
/// TCP port where TVs on the local network read the sent videos (DLNA).
pub const CAST_PORT: u16 = 47_816;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkSettings {
    /// True: automatic opening through UPnP; false: manual forwarding.
    /// Disabled by default: asking the router to open ports to this
    /// PC is a choice the user makes themselves (Settings › Network).
    pub upnp: bool,
    /// Torrents (TCP).
    pub torrent_port: u16,
    /// Listing exchange with other Veldra instances (TCP).
    #[serde(rename = "fiche_port")]
    pub listing_port: u16,
    /// DHT node (UDP).
    pub dht_port: u16,
    /// VPN network card through which everything must go; empty: none.
    /// If it disappears, the service cuts its traffic instead of going through
    /// the normal connection.
    pub vpn_interface: String,
    /// Network word (optional). Empty: the day's DHT rendezvous point
    /// is computed from the source code alone, public and identical for
    /// everyone: anyone can therefore query it and get the
    /// list of all users active that day. With a word known only
    /// to trusted people, the rendezvous becomes unfindable without it;
    /// this PC then no longer joins the public network.
    pub rendezvous_key: String,
    /// With a chosen VPN: ask the VPN for an open port (NAT-PMP, Proton
    /// VPN...) and follow its changes. The torrent engine then listens on
    /// that port instead of `torrent_port`.
    pub vpn_port_forward: bool,
    /// NAT-PMP gateway of the VPN; empty: the first address of the VPN
    /// network (10.2.0.1 on Proton VPN for address 10.2.0.2).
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
    /// Ports outside 1024–65535, taken by the local API or duplicated:
    /// back to default values.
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
        // A private IPv4 address only (the gateway is inside the VPN).
        self.vpn_gateway = match self.vpn_gateway.trim().parse::<std::net::Ipv4Addr>() {
            Ok(ip) if !is_public_ipv4(ip) && !ip.is_unspecified() && !ip.is_loopback() => {
                ip.to_string()
            }
            _ => String::new(),
        };
        // The DHT is on UDP: it can share a number with a TCP port.
        if self.torrent_port == self.listing_port {
            self.torrent_port = d.torrent_port;
            self.listing_port = d.listing_port;
        }
        self
    }

    /// True if a port changed: the service must restart to apply it.
    pub fn ports_differ(&self, other: &Self) -> bool {
        (self.torrent_port, self.listing_port, self.dht_port)
            != (other.torrent_port, other.listing_port, other.dht_port)
            || self.vpn_interface != other.vpn_interface
            || self.rendezvous_key != other.rendezvous_key
            || self.vpn_port_forward != other.vpn_port_forward
            || self.vpn_gateway != other.vpn_gateway
    }
}

/// Address of the router (default gateway), read from the routing table.
#[cfg(target_os = "linux")]
pub fn default_gateway() -> Option<std::net::Ipv4Addr> {
    let table = std::fs::read_to_string("/proc/net/route").ok()?;
    parse_route_table(&table)
}

#[cfg(not(target_os = "linux"))]
pub fn default_gateway() -> Option<std::net::Ipv4Addr> {
    None
}

/// `/proc/net/route`: the route with destination 00000000 gives the gateway,
/// in little-endian hexadecimal.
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

/// Address reachable on the Internet: neither local, nor private, nor reserved.
/// The service refuses to call any other address received from the network (a
/// DHT peer, a proposed source), so that it cannot be made to query
/// the router, another device on the local network or the PC itself.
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
        // Shared by operators (CGNAT), 100.64.0.0/10.
        || (a == 100 && (64..128).contains(&b))
        // IETF protocols 192.0.0.0/24, benchmarking 198.18.0.0/15.
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (b == 18 || b == 19))
        // Reserved for later, 240.0.0.0/4.
        || a >= 240)
}

pub fn is_public_ipv6(ip: std::net::Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_ipv4(v4);
    }
    let [first, second, ..] = ip.segments();
    // Only global addresses 2000::/3 are public: the rest
    // (::/8 including the old "IPv4-compatible" addresses such as
    // ::127.0.0.1, fc00::/7, fe80::/10, multicast...) stays refused.
    (first & 0xe000) == 0x2000
        // Documentation 2001:db8::/32, Teredo 2001::/32 (hides an
        // IPv4 address), 6to4 2002::/16 (same).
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
