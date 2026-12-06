//! Allumer une télé en veille (Wake-on-LAN) : « paquet magique » envoyé à
//! son adresse matérielle, apprise quand on l'a vue allumée. Il faut que la
//! télé l'accepte (option du genre « Allumer via le réseau »).

use std::net::{Ipv4Addr, UdpSocket};

/// Adresse matérielle d'un appareil du réseau, d'après la table ARP du système.
pub fn mac_of(ip: Ipv4Addr) -> Option<String> {
    let table = arp_table()?;
    let ip = ip.to_string();
    table.lines().find_map(|line| {
        let mut words = line.split_whitespace();
        if words.next() != Some(ip.as_str()) {
            return None;
        }
        words.find_map(normalize_mac)
    })
}

#[cfg(target_os = "linux")]
fn arp_table() -> Option<String> {
    std::fs::read_to_string("/proc/net/arp").ok()
}

#[cfg(not(target_os = "linux"))]
fn arp_table() -> Option<String> {
    let mut cmd = veldra_core::process::command("arp");
    cmd.arg("-a");
    let out = cmd.output().ok()?;
    Some(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `aa:bb:cc:dd:ee:ff` (accepte aussi `aa-bb-…`) ; rien pour une adresse vide.
fn normalize_mac(word: &str) -> Option<String> {
    let parts: Vec<&str> = word.split([':', '-']).collect();
    if parts.len() != 6
        || !parts
            .iter()
            .all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return None;
    }
    let mac = parts.join(":").to_ascii_lowercase();
    (mac != "00:00:00:00:00:00" && mac != "ff:ff:ff:ff:ff:ff").then_some(mac)
}

/// Envoie le paquet magique (diffusion sur chaque réseau local).
pub fn wake(mac: &str, local_ips: &[Ipv4Addr]) -> anyhow::Result<()> {
    let bytes = normalize_mac(mac)
        .ok_or_else(|| anyhow::anyhow!("Adresse matérielle invalide."))?
        .split(':')
        .map(|p| u8::from_str_radix(p, 16))
        .collect::<Result<Vec<u8>, _>>()?;
    let mut packet = vec![0xffu8; 6];
    for _ in 0..16 {
        packet.extend_from_slice(&bytes);
    }
    let mut sent = false;
    for ip in local_ips {
        if let Ok(s) = UdpSocket::bind((*ip, 0)) {
            let _ = s.set_broadcast(true);
            let o = ip.octets();
            for target in [Ipv4Addr::BROADCAST, Ipv4Addr::new(o[0], o[1], o[2], 255)] {
                for port in [9, 7] {
                    sent |= s.send_to(&packet, (target, port)).is_ok();
                }
            }
        }
    }
    anyhow::ensure!(
        sent,
        "Impossible d'envoyer le signal d'allumage sur le réseau."
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses_materielles() {
        assert_eq!(
            normalize_mac("AA-BB-CC-DD-EE-0F").as_deref(),
            Some("aa:bb:cc:dd:ee:0f")
        );
        assert_eq!(normalize_mac("00:00:00:00:00:00"), None);
        assert_eq!(normalize_mac("0x2"), None);
    }
}
