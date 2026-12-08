//! Autorisation dans le pare-feu du PC (Réglages > Réseau).
//!
//! Même quand la box laisse entrer les connexions, le pare-feu du PC peut
//! les refuser. Ce module ajoute les règles nécessaires, après la demande
//! d'autorisation du système : fenêtre de mot de passe (pkexec) sous Linux,
//! contrôle de compte d'utilisateur (UAC) sous Windows. Les ports viennent
//! des réglages : ce sont des nombres, jamais du texte libre.

use serde::Serialize;
use veldra_core::network::NetworkSettings;
use veldra_core::settings::Settings;

use crate::commands::{blocking, CommandResult};

#[derive(Serialize)]
pub struct FirewallState {
    /// « ufw », « firewalld », « windows » ou « aucun ».
    pub kind: &'static str,
    pub active: bool,
}

#[tauri::command]
pub async fn firewall_state() -> CommandResult<FirewallState> {
    blocking(|| Ok(detect())).await
}

#[tauri::command]
pub async fn firewall_allow() -> CommandResult<()> {
    blocking(|| {
        let network = Settings::load().network;
        match detect().kind {
            "ufw" => pkexec(&ufw_script(&network)),
            "firewalld" => pkexec(&firewalld_script(&network)),
            "windows" => windows_allow(),
            _ => Err("Aucun pare-feu à régler sur ce PC.".into()),
        }
    })
    .await
}

fn detect() -> FirewallState {
    if cfg!(windows) {
        return FirewallState {
            kind: "windows",
            active: true,
        };
    }
    let ok = |cmd: &str, args: &[&str]| {
        veldra_core::process::command(cmd)
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if ok("systemctl", &["is-active", "--quiet", "ufw"]) {
        FirewallState {
            kind: "ufw",
            active: true,
        }
    } else if ok("firewall-cmd", &["--state"]) {
        FirewallState {
            kind: "firewalld",
            active: true,
        }
    } else {
        FirewallState {
            kind: "aucun",
            active: false,
        }
    }
}

/// Règles ufw : les trois ports de Veldra Mesh, plus les réponses UPnP de la
/// box. Certaines box (Livebox) répondent depuis un port quelconque : ufw
/// prend alors la réponse pour une connexion entrante et la jette.
fn ufw_script(n: &NetworkSettings) -> String {
    let mut rules = vec![
        format!("ufw allow {}/tcp comment 'Veldra Mesh'", n.torrent_port),
        format!("ufw allow {}/tcp comment 'Veldra Mesh'", n.fiche_port),
        format!("ufw allow {}/udp comment 'Veldra Mesh'", n.dht_port),
        // Envoi sur la télé : la télé lit la vidéo sur ce port, et les
        // réponses de recherche des télés (SSDP) viennent du port 1900.
        format!(
            "ufw allow {}/tcp comment 'Veldra Mesh tele'",
            veldra_core::network::CAST_PORT
        ),
    ];
    for net in LAN_NETS {
        rules.push(format!(
            "ufw allow proto udp from {net} port 1900 comment 'Veldra Mesh tele'"
        ));
    }
    // Torznab (Prowlarr dans Docker, sur un NAS) : réseau local seulement.
    for net in TORZNAB_NETS {
        rules.push(format!(
            "ufw allow proto tcp from {net} to any port {} comment 'Veldra Mesh Torznab'",
            veldra_core::local_api::PORT
        ));
    }
    if let Some(gw) = veldra_core::network::default_gateway() {
        rules.push(format!(
            "ufw allow proto udp from {gw} comment 'Veldra Mesh UPnP (box)'"
        ));
    }
    rules.join(" && ")
}

/// Réseaux locaux d'où peuvent répondre les télés.
const LAN_NETS: [&str; 3] = ["192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12"];
/// Réseaux d'où Prowlarr peut chercher (Torznab) : box, Docker, Tailscale.
const TORZNAB_NETS: [&str; 4] = [
    "192.168.0.0/16",
    "10.0.0.0/8",
    "172.16.0.0/12",
    "100.64.0.0/10",
];

fn firewalld_script(n: &NetworkSettings) -> String {
    let box_rule = veldra_core::network::default_gateway()
        .map(|gw| {
            format!(
                " --add-rich-rule='rule family=ipv4 source address={gw} protocol value=udp accept'"
            )
        })
        .unwrap_or_default();
    let tv_rules: String = LAN_NETS
        .iter()
        .map(|net| {
            format!(
                " --add-rich-rule='rule family=ipv4 source address={net} source-port port=1900 protocol=udp accept'"
            )
        })
        .collect();
    let torznab_rules: String = TORZNAB_NETS
        .iter()
        .map(|net| {
            format!(
                " --add-rich-rule='rule family=ipv4 source address={net} port port={} protocol=tcp accept'",
                veldra_core::local_api::PORT
            )
        })
        .collect();
    format!(
        "firewall-cmd --permanent --add-port={}/tcp --add-port={}/tcp --add-port={}/udp --add-port={}/tcp{box_rule}{tv_rules}{torznab_rules} && firewall-cmd --reload",
        n.torrent_port,
        n.fiche_port,
        n.dht_port,
        veldra_core::network::CAST_PORT
    )
}

/// Lance un script en administrateur ; le système demande le mot de passe.
fn pkexec(script: &str) -> CommandResult<()> {
    let status = veldra_core::process::command("pkexec")
        .args(["/bin/sh", "-c", script])
        .status()
        .map_err(|_| {
            "pkexec est introuvable : lancez les commandes affichées dans un terminal.".to_owned()
        })?;
    match status.code() {
        Some(0) => Ok(()),
        Some(126) => Err("Autorisation refusée.".into()),
        _ => Err("Le pare-feu n'a pas accepté les règles.".into()),
    }
}

/// Une règle pour le service `veldrad` (tous ses ports), après accord UAC.
fn windows_allow() -> CommandResult<()> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("veldrad.exe")))
        .filter(|p| p.exists())
        .ok_or("Service introuvable.")?;
    // Script PowerShell passé encodé (UTF-16 LE, base 64) : aucun souci de
    // guillemets avec un chemin qui contient des espaces.
    let path = exe.to_string_lossy().replace('\'', "''");
    let script = format!(
        "Start-Process -FilePath netsh -Verb RunAs -Wait -WindowStyle Hidden -ArgumentList \
         'advfirewall firewall add rule name=\"Veldra Mesh\" dir=in action=allow enable=yes program=\"{path}\"'"
    );
    let utf16: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let status = veldra_core::process::command("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            &base64(&utf16),
        ])
        .status()
        .map_err(|_| "PowerShell est introuvable.".to_owned())?;
    if status.success() {
        Ok(())
    } else {
        Err("Autorisation refusée.".into())
    }
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ALPHABET[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_correct() {
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn regles_avec_les_ports_des_reglages() {
        let n = NetworkSettings {
            torrent_port: 50_001,
            ..Default::default()
        };
        let s = ufw_script(&n);
        assert!(s.starts_with("ufw allow 50001/tcp"));
        assert!(s.contains("47814/udp"));
        assert!(firewalld_script(&n).contains("--add-port=50001/tcp"));
        // Torznab : réseau local seulement, jamais « ufw allow 47811/tcp ».
        assert!(s.contains("ufw allow proto tcp from 192.168.0.0/16 to any port 47811"));
        assert!(!s.contains("allow 47811/tcp"));
        assert!(firewalld_script(&n).contains("source address=172.16.0.0/12 port port=47811"));
    }
}
