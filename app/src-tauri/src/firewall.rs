//! Authorization in the PC firewall (Settings > Network).
//!
//! Even when the router lets connections in, the PC firewall may
//! refuse them. This module adds the necessary rules, after the system's
//! authorization prompt: password window (pkexec) on Linux,
//! User Account Control (UAC) on Windows. The ports come from
//! the settings: they are numbers, never free text.

use serde::Serialize;
use veldra_core::network::NetworkSettings;
use veldra_core::settings::Settings;

use crate::commands::{blocking, CommandResult};

#[derive(Serialize)]
pub struct FirewallState {
    /// "ufw", "firewalld", "windows" or "aucun".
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

/// ufw rules: the three Veldra Mesh ports, plus the UPnP answers of the
/// router. Some routers (Livebox) answer from any port: ufw
/// then takes the answer for an incoming connection and drops it.
fn ufw_script(n: &NetworkSettings) -> String {
    let mut rules = vec![
        format!("ufw allow {}/tcp comment 'Veldra Mesh'", n.torrent_port),
        format!("ufw allow {}/tcp comment 'Veldra Mesh'", n.listing_port),
        format!("ufw allow {}/udp comment 'Veldra Mesh'", n.dht_port),
        // Casting to the TV: the TV reads the video on this port, and the
        // search answers from TVs (SSDP) come from port 1900.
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
    // Torznab (Prowlarr in Docker, on a NAS): local network only.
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

/// Local networks from which TVs can answer.
const LAN_NETS: [&str; 3] = ["192.168.0.0/16", "10.0.0.0/8", "172.16.0.0/12"];
/// Networks from which Prowlarr can search (Torznab): router, Docker, Tailscale.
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
        n.listing_port,
        n.dht_port,
        veldra_core::network::CAST_PORT
    )
}

/// Runs a script as administrator; the system asks for the password.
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

/// A rule for the `veldrad` service (all its ports), after UAC approval.
fn windows_allow() -> CommandResult<()> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| Some(p.parent()?.join("veldrad.exe")))
        .filter(|p| p.exists())
        .ok_or("Service introuvable.")?;
    // PowerShell script passed encoded (UTF-16 LE, base 64): no quoting
    // trouble with a path that contains spaces.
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
    fn rules_with_ports_from_settings() {
        let n = NetworkSettings {
            torrent_port: 50_001,
            ..Default::default()
        };
        let s = ufw_script(&n);
        assert!(s.starts_with("ufw allow 50001/tcp"));
        assert!(s.contains("47814/udp"));
        assert!(firewalld_script(&n).contains("--add-port=50001/tcp"));
        // Torznab: local network only, never "ufw allow 47811/tcp".
        assert!(s.contains("ufw allow proto tcp from 192.168.0.0/16 to any port 47811"));
        assert!(!s.contains("allow 47811/tcp"));
        assert!(firewalld_script(&n).contains("source address=172.16.0.0/12 port port=47811"));
    }
}
