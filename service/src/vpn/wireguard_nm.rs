//! WireGuard tunnels entrusted to NetworkManager (Linux): see `wireguard`
//! for the "Veldra only" setting (separate table and per-address rule).

use std::path::Path;
use std::process::Stdio;

use super::wireguard::{write_private, Parsed, Tunnel, PREFIX};

/// Routing table specific to Veldra's tunnels.
const TABLE: u32 = 51_820;
const RULE_PRIORITY: u32 = 31_000;

fn nmcli(args: &[&str]) -> Result<String, String> {
    let out = veldra_core::process::command("nmcli")
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "NetworkManager (nmcli) est introuvable sur ce PC.".to_owned())?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        let first = err.lines().next().unwrap_or("").trim().to_owned();
        Err(format!("NetworkManager a refusé : {first}"))
    }
}

/// Veldra tunnels known to NetworkManager.
pub fn list() -> Vec<Tunnel> {
    if !cfg!(target_os = "linux") {
        return Vec::new();
    }
    let Ok(out) = nmcli(&["-t", "-f", "NAME,TYPE,DEVICE", "connection", "show"]) else {
        return Vec::new();
    };
    out.lines()
        .filter_map(|line| {
            let mut parts = line.split(':');
            let (name, kind, device) = (parts.next()?, parts.next()?, parts.next().unwrap_or(""));
            (name.starts_with(PREFIX) && kind == "wireguard").then(|| Tunnel {
                interface: name.to_owned(),
                endpoint: endpoint_of(name).unwrap_or_default(),
                active: !device.is_empty(),
            })
        })
        .collect()
}

fn endpoint_of(name: &str) -> Option<String> {
    let out = nmcli(&["-t", "-f", "wireguard.peers", "connection", "show", name]).ok()?;
    // "… endpoint=host:51820 …": only the server name is kept.
    let at = out.find("endpoint=")? + "endpoint=".len();
    let rest = &out[at..];
    let end = rest.find([' ', ',', ';', '\n']).unwrap_or(rest.len());
    rest[..end]
        .rsplit_once(':')
        .map(|(host, _)| host.to_owned())
}

/// Entrusts the tunnel to NetworkManager and configures it for Veldra only.
pub fn install(name: &str, text: &str, parsed: &Parsed) -> Result<(), String> {
    if !cfg!(target_os = "linux") {
        return Err("L'import WireGuard n'est pas encore disponible sur ce système. En attendant, lancez le VPN puis choisissez sa carte ci-dessous.".into());
    }
    // NetworkManager names the connection after the file: private copy
    // under the right name, deleted right after.
    let dir = private_dir()?;
    let copy = dir.path().join(format!("{name}.conf"));
    write_private(&copy, text)?;
    let imported = nmcli(&[
        "connection",
        "import",
        "type",
        "wireguard",
        "file",
        path_str(&copy)?,
    ]);
    drop(dir); // deletes the copy and the folder
    imported?;

    let rule = format!(
        "priority {RULE_PRIORITY} from {} table {TABLE}",
        parsed.address
    );
    let table = TABLE.to_string();
    let configured = nmcli(&[
        "connection",
        "modify",
        name,
        "connection.autoconnect",
        "no",
        "wireguard.ip4-auto-default-route",
        "0",
        "wireguard.ip6-auto-default-route",
        "0",
        "ipv4.route-table",
        &table,
        "ipv4.routing-rules",
        &rule,
        "ipv4.ignore-auto-dns",
        "yes",
        "ipv4.dns",
        "",
        "ipv4.dns-search",
        "",
        "ipv6.method",
        "disabled",
    ]);
    if let Err(e) = configured {
        // Never a half-configured tunnel: it would take all the PC's traffic.
        let _ = nmcli(&["connection", "delete", name]);
        return Err(e);
    }
    Ok(())
}

/// Brings the tunnel up (if it is Veldra's).
pub fn up(name: &str) -> Result<(), String> {
    if !name.starts_with(PREFIX) {
        return Err("Ce tunnel n'est pas géré par Veldra.".into());
    }
    nmcli(&["connection", "up", name]).map(|_| ())
}

/// Removes a Veldra tunnel.
pub fn remove(name: &str) -> Result<(), String> {
    if !name.starts_with(PREFIX) || !list().iter().any(|t| t.interface == name) {
        return Err("Tunnel introuvable.".into());
    }
    nmcli(&["connection", "delete", name]).map(|_| ())
}

/// Temporary folder with an unpredictable name, accessible to this account only
/// (0700): nobody else on the PC can slip their own file in
/// before the import. In the session's runtime folder if it exists.
fn private_dir() -> Result<tempfile::TempDir, String> {
    let base = std::env::var_os("XDG_RUNTIME_DIR")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    tempfile::Builder::new()
        .prefix("veldra-wg-")
        .tempdir_in(base)
        .map_err(|_| "Dossier temporaire indisponible.".to_owned())
}

fn path_str(path: &Path) -> Result<&str, String> {
    path.to_str()
        .ok_or_else(|| "Chemin de fichier invalide.".to_owned())
}
