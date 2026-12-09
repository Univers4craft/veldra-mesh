//! Recherche des télés du réseau local : appel SSDP (UPnP) aux lecteurs
//! DLNA (« MediaRenderer »), puis lecture de leur description pour trouver
//! leur nom et l'adresse de commande de la lecture (AVTransport).

use std::collections::HashSet;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
use serde::{Deserialize, Serialize};
use url::Url;

use super::http;

const SSDP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
const RENDERER: &str = "urn:schemas-upnp-org:device:MediaRenderer:1";
const LISTEN: Duration = Duration::from_secs(3);

/// Une télé (ou tout lecteur DLNA) du réseau local.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tv {
    /// Identifiant UPnP stable (UDN).
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub model: String,
    pub ip: Ipv4Addr,
    /// Adresse de sa description (pour la retrouver après l'avoir allumée).
    pub location: String,
    /// Adresse de commande AVTransport.
    pub control: String,
    /// Adresse matérielle, pour l'allumer à distance (Wake-on-LAN).
    #[serde(default)]
    pub mac: Option<String>,
    /// Vue lors de la dernière recherche.
    #[serde(default)]
    pub online: bool,
}

/// Adresses IPv4 privées de ce PC (une par carte réseau).
pub fn local_ips() -> Vec<Ipv4Addr> {
    NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|card| card.addr)
        .filter_map(|a| match a {
            Addr::V4(v4) if v4.ip.is_private() => Some(v4.ip),
            _ => None,
        })
        .collect()
}

/// Cherche les lecteurs DLNA pendant quelques secondes.
pub fn search() -> Vec<Tv> {
    let mut locations = HashSet::new();
    let sockets: Vec<UdpSocket> = local_ips()
        .into_iter()
        .filter_map(|ip| UdpSocket::bind((ip, 0)).ok())
        .collect();
    let ask = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {RENDERER}\r\n\r\n"
    );
    for s in &sockets {
        let _ = s.set_read_timeout(Some(Duration::from_millis(200)));
        for _ in 0..2 {
            let _ = s.send_to(ask.as_bytes(), SSDP);
        }
    }
    let end = Instant::now() + LISTEN;
    let mut buf = [0u8; 2048];
    while Instant::now() < end {
        for s in &sockets {
            if let Ok((n, from)) = s.recv_from(&mut buf) {
                if !http::is_lan(from.ip()) {
                    continue;
                }
                if let Some(loc) = location(&String::from_utf8_lossy(&buf[..n])) {
                    locations.insert(loc);
                }
            }
        }
        if sockets.is_empty() {
            break;
        }
    }
    let handles: Vec<_> = locations
        .into_iter()
        .map(|loc| std::thread::spawn(move || describe(&loc).ok()))
        .collect();
    let mut found: Vec<Tv> = handles
        .into_iter()
        .filter_map(|h| h.join().ok().flatten())
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found.dedup_by(|a, b| a.id == b.id);
    found
}

/// En-tête `LOCATION` d'une réponse SSDP.
fn location(reply: &str) -> Option<String> {
    reply
        .lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case("location"))
        .map(|(_, v)| v.trim().to_owned())
}

/// Lit la description d'un appareil.
pub fn describe(location: &str) -> anyhow::Result<Tv> {
    let xml = http::get(location)?;
    let base = Url::parse(location)?;
    let mut tv = parse_description(&xml, &base)?;
    tv.mac = super::wake::mac_of(tv.ip);
    tv.online = true;
    Ok(tv)
}

fn parse_description(xml: &str, location: &Url) -> anyhow::Result<Tv> {
    let doc = roxmltree::Document::parse(xml)?;
    let text = |node: roxmltree::Node, name: &str| {
        node.children()
            .find(|c| c.tag_name().name() == name)
            .and_then(|c| c.text())
            .map(|t| t.trim().to_owned())
    };
    let root = doc.root_element();
    let base = text(root, "URLBase")
        .and_then(|b| Url::parse(&b).ok())
        .unwrap_or_else(|| location.clone());
    let device = root
        .descendants()
        .find(|n| n.tag_name().name() == "device")
        .ok_or_else(|| anyhow::anyhow!("Description sans appareil."))?;
    let service = root
        .descendants()
        .filter(|n| n.tag_name().name() == "service")
        .find(|s| text(*s, "serviceType").is_some_and(|t| t.contains(":AVTransport:")))
        .ok_or_else(|| anyhow::anyhow!("Cet appareil ne sait pas lire de vidéo."))?;
    let control = base.join(&text(service, "controlURL").unwrap_or_default())?;
    let addr = http::lan_addr(&control)?;
    let IpAddr::V4(ip) = addr.ip() else {
        anyhow::bail!("Adresse IPv6 non prise en charge.");
    };
    Ok(Tv {
        id: text(device, "UDN").unwrap_or_else(|| format!("ip:{ip}")),
        name: text(device, "friendlyName").unwrap_or_else(|| ip.to_string()),
        model: text(device, "modelName").unwrap_or_default(),
        ip,
        location: location.to_string(),
        control: control.to_string(),
        mac: None,
        online: false,
    })
}

/// Adresse de ce PC vue depuis la télé (la carte réseau qui la joint).
pub fn local_ip_for(tv: Ipv4Addr) -> Option<Ipv4Addr> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    s.connect(SocketAddr::from((tv, 9))).ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DESC: &str = r#"<?xml version="1.0"?>
<root xmlns="urn:schemas-upnp-org:device-1-0">
  <device>
    <deviceType>urn:schemas-upnp-org:device:MediaRenderer:1</deviceType>
    <friendlyName>[TV] Salon</friendlyName>
    <modelName>UE55</modelName>
    <UDN>uuid:1234</UDN>
    <serviceList>
      <service><serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType><controlURL>/rc</controlURL></service>
      <service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>upnp/control/AVTransport1</controlURL></service>
    </serviceList>
  </device>
</root>"#;

    #[test]
    fn reads_a_description() {
        let loc = Url::parse("http://192.168.1.30:9197/dmr").unwrap();
        let tv = parse_description(DESC, &loc).unwrap();
        assert_eq!(tv.name, "[TV] Salon");
        assert_eq!(tv.id, "uuid:1234");
        assert_eq!(
            tv.control,
            "http://192.168.1.30:9197/upnp/control/AVTransport1"
        );
        assert_eq!(tv.ip, Ipv4Addr::new(192, 168, 1, 30));
    }

    #[test]
    fn refuses_command_outside_local_network() {
        let evil = DESC.replace("upnp/control/AVTransport1", "http://8.8.8.8/x");
        let loc = Url::parse("http://192.168.1.30:9197/dmr").unwrap();
        assert!(parse_description(&evil, &loc).is_err());
    }

    #[test]
    fn ssdp_response() {
        let r = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.1.30:9197/dmr\r\n\r\n";
        assert_eq!(location(r).as_deref(), Some("http://192.168.1.30:9197/dmr"));
    }
}
