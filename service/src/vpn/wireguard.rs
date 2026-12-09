//! Tunnels WireGuard importés depuis le fichier `.conf` d'un fournisseur de
//! VPN (Proton VPN, Mullvad, IVPN, AirVPN, Windscribe…).
//!
//! Sous Linux, le tunnel est confié à NetworkManager (sans droits
//! administrateur), réglé pour ne servir **qu'à Veldra Mesh** :
//! - ses routes, route par défaut comprise, vont dans une table à part ;
//! - une règle n'y envoie que ce qui part de l'adresse du tunnel, celle à
//!   laquelle le service se lie (voir `vpn::bind_ip`) ;
//! - ni DNS ni route du reste du PC ne changent ;
//! - il ne démarre pas tout seul : le service le lève quand il en a besoin.
//!
//! La clé privée reste dans la connexion de NetworkManager (fichier lisible
//! par l'administrateur seul) ; le fichier importé n'est ni modifié ni
//! supprimé.
//!
//! Le travail avec NetworkManager est dans `wireguard_nm` ; sous Windows,
//! voir `wireguard_windows` (client officiel WireGuard pour Windows).

use std::net::Ipv4Addr;
use std::path::Path;

use serde::Serialize;

#[cfg(not(windows))]
use super::wireguard_nm::install;
#[cfg(not(windows))]
pub use super::wireguard_nm::{list, remove, up};
#[cfg(windows)]
use super::wireguard_windows::install;
#[cfg(windows)]
pub use super::wireguard_windows::{list, remove, up};

/// Début du nom des tunnels gérés par Veldra (nom de la carte réseau aussi :
/// 15 caractères au plus sous Linux).
pub const PREFIX: &str = "vwg-";
pub(super) const MAX_FILE: u64 = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Tunnel {
    /// Nom de la connexion et de la carte réseau (« vwg-fr-12 »).
    pub interface: String,
    /// Serveur du fournisseur, sans le port (« fr-12.protonvpn.net »).
    pub endpoint: String,
    pub active: bool,
}

/// Ce qu'on lit du fichier : de quoi vérifier qu'il s'agit bien d'un
/// WireGuard complet, et l'adresse du tunnel pour la règle de routage.
#[derive(Debug, PartialEq)]
pub struct Parsed {
    pub address: Ipv4Addr,
    pub endpoint: String,
}

/// Lit un `.conf` WireGuard. Refuse ce qui n'en est pas un.
pub fn parse(text: &str) -> Result<Parsed, String> {
    let mut section = "";
    let (mut key, mut address, mut peer_key, mut endpoint) = (false, None, false, None);
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            section = if line.eq_ignore_ascii_case("[interface]") {
                "interface"
            } else if line.eq_ignore_ascii_case("[peer]") {
                "peer"
            } else {
                "autre"
            };
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            return Err("Ce fichier n'est pas une configuration WireGuard.".into());
        };
        let (name, value) = (name.trim().to_ascii_lowercase(), value.trim());
        match (section, name.as_str()) {
            ("interface", "privatekey") => key = !value.is_empty(),
            ("interface", "address") => {
                address = value
                    .split(',')
                    .filter_map(|a| a.trim().split('/').next()?.parse::<Ipv4Addr>().ok())
                    .next();
            }
            ("peer", "publickey") => peer_key = !value.is_empty(),
            ("peer", "endpoint") => {
                endpoint = value
                    .rsplit_once(':')
                    .map(|(host, _)| host.trim_matches(['[', ']']).to_owned());
            }
            _ => {}
        }
    }
    match (key, address, peer_key, endpoint) {
        (true, Some(address), true, Some(endpoint)) if !endpoint.is_empty() => {
            Ok(Parsed { address, endpoint })
        }
        (_, None, _, _) => Err("Le fichier n'a pas d'adresse IPv4 pour le tunnel.".into()),
        _ => Err("Ce fichier n'est pas une configuration WireGuard complète.".into()),
    }
}

/// Nom de carte tiré du nom du fichier : « wg-FR-12.conf » → « vwg-fr-12 ».
pub fn interface_name(file_stem: &str, taken: &[String]) -> String {
    let clean: String = file_stem
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let clean = clean
        .trim_start_matches("wg-")
        .trim_start_matches("wireguard-")
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let base: String = format!("{PREFIX}{clean}").chars().take(15).collect();
    let base = base.trim_end_matches('-').to_owned();
    let base = if base.len() <= PREFIX.len() {
        format!("{PREFIX}vpn")
    } else {
        base
    };
    if !taken.contains(&base) {
        return base;
    }
    (2..100)
        .map(|n| {
            let suffix = format!("-{n}");
            let keep = 15 - suffix.len();
            format!("{}{suffix}", base.chars().take(keep).collect::<String>())
        })
        .find(|name| !taken.contains(name))
        .unwrap_or(base)
}

/// Importe `path` et règle le tunnel pour Veldra seul. Renvoie son nom.
pub fn import(path: &Path) -> Result<Tunnel, String> {
    let meta = std::fs::metadata(path).map_err(|_| "Fichier introuvable.".to_owned())?;
    if meta.len() > MAX_FILE {
        return Err("Ce fichier est trop gros pour une configuration WireGuard.".into());
    }
    let text = std::fs::read_to_string(path).map_err(|_| "Fichier illisible.".to_owned())?;
    let parsed = parse(&text)?;
    let taken: Vec<String> = list().into_iter().map(|t| t.interface).collect();
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("vpn");
    let name = interface_name(stem, &taken);
    install(&name, &text, &parsed)?;
    Ok(Tunnel {
        interface: name,
        endpoint: parsed.endpoint,
        active: false,
    })
}

pub(super) fn write_private(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|_| "Copie du fichier impossible.".to_owned())?;
    file.write_all(text.as_bytes())
        .map_err(|_| "Copie du fichier impossible.".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str = "# Proton\n[Interface]\nPrivateKey = aGVsbG8=\nAddress = 10.2.0.2/32, fd00::2/128\nDNS = 10.2.0.1\n\n[Peer]\nPublicKey = d29ybGQ=\nAllowedIPs = 0.0.0.0/0\nEndpoint = 185.159.157.1:51820\n";

    #[test]
    fn reads_a_wireguard_file() {
        let p = parse(CONF).unwrap();
        assert_eq!(p.address, Ipv4Addr::new(10, 2, 0, 2));
        assert_eq!(p.endpoint, "185.159.157.1");
        assert!(parse("[Interface]\nPrivateKey = x\n").is_err());
        assert!(parse("client\ndev tun\nremote vpn.example 1194").is_err());
    }

    #[test]
    fn names_the_adapter() {
        assert_eq!(interface_name("wg-FR-12", &[]), "vwg-fr-12");
        assert_eq!(
            interface_name("Proton FR#12 (Paris)", &[]),
            "vwg-proton-fr-1"
        );
        assert_eq!(
            interface_name("wg-FR-12", &["vwg-fr-12".into()]),
            "vwg-fr-12-2"
        );
        assert_eq!(interface_name("###", &[]), "vwg-vpn");
        assert!(interface_name("très-long-nom-de-serveur-wireguard", &[]).len() <= 15);
    }
}
