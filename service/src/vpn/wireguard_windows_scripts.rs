//! Texts prepared for WireGuard for Windows: the sanitized copy of the
//! `.conf` file and the PowerShell scripts launched with administrator
//! rights (see `wireguard_windows`).
//!
//! Nothing here touches the system: these are simple text functions,
//! verified by the tests on all systems.
//!
//! No value coming from outside is pasted as is into a
//! script: paths (which may contain an apostrophe, "O'Brien")
//! are written there in base64 and decoded by PowerShell, and the tunnel name
//! has only lowercase letters, digits and hyphens (checked
//! beforehand).

use base64::Engine;

/// Metric of the default route added on the tunnel's card: much
/// higher than that of the real connection (25 to 50 usually), it
/// is never chosen for the PC's ordinary traffic.
pub const ROUTE_METRIC: u32 = 9000;

/// Copy of the `.conf` for WireGuard for Windows, set up for Veldra only:
/// - `Table = off`: WireGuard adds no route, not even the default
///   one;
/// - no `DNS`: the PC's DNS does not change;
/// - only the useful keys are kept (neither `PostUp` nor a script of any
///   kind);
/// - `AllowedIPs = 0.0.0.0/0` becomes `0.0.0.0/1, 128.0.0.0/1` (same thing
///   for `::/0`): the same addresses go through the tunnel, but
///   WireGuard for Windows does not enable its "kill switch", a firewall
///   that would block all the PC's traffic outside the tunnel.
pub fn sanitize(text: &str) -> String {
    let mut out = String::new();
    let mut section = "";
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            section = if line.eq_ignore_ascii_case("[interface]") {
                out.push_str("[Interface]\nTable = off\n");
                "interface"
            } else if line.eq_ignore_ascii_case("[peer]") {
                out.push_str("\n[Peer]\n");
                "peer"
            } else {
                "autre"
            };
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        let lower = key.to_ascii_lowercase();
        let keep = matches!(
            (section, lower.as_str()),
            ("interface", "privatekey" | "address" | "listenport" | "mtu")
                | (
                    "peer",
                    "publickey" | "presharedkey" | "endpoint" | "persistentkeepalive"
                )
        );
        if keep {
            out.push_str(&format!("{key} = {value}\n"));
        } else if section == "peer" && lower == "allowedips" {
            out.push_str(&format!("AllowedIPs = {}\n", split_default(value)));
        }
    }
    out
}

fn split_default(allowed: &str) -> String {
    allowed
        .split(',')
        .map(str::trim)
        .filter(|a| !a.is_empty())
        .map(|a| match a {
            "0.0.0.0/0" => "0.0.0.0/1, 128.0.0.0/1",
            "::/0" => "::/1, 8000::/1",
            other => other,
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Name accepted in the scripts and as a Windows tunnel name (32
/// characters at most): "vwg-" then lowercase letters, digits, hyphens.
pub fn valid_name(name: &str) -> bool {
    name.starts_with(super::wireguard::PREFIX)
        && name.len() <= 32
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Waits for the IPv4 address of the tunnel's card, then adds the default route
/// there with a high metric if it is missing (`throw 'carte'` without a card).
const ROUTE: &str = r#"
$ip = $null
for ($i = 0; $i -lt 120 -and -not $ip; $i++) {
    $ip = Get-NetIPAddress -InterfaceAlias $name -AddressFamily IPv4 -ErrorAction SilentlyContinue
    if (-not $ip) { Start-Sleep -Seconds 1 }
}
if (-not $ip) { throw 'carte' }
$idx = @($ip)[0].InterfaceIndex
function Set-VeldraRoute($store) {
    $old = Get-NetRoute -InterfaceIndex $idx -DestinationPrefix '0.0.0.0/0' -PolicyStore $store -ErrorAction SilentlyContinue
    if (-not $old) {
        New-NetRoute -InterfaceIndex $idx -DestinationPrefix '0.0.0.0/0' -NextHop '0.0.0.0' -RouteMetric __METRIC__ -PolicyStore $store | Out-Null
    }
}
Set-VeldraRoute 'ActiveStore'
"#;

const INSTALL: &str = r#"$ErrorActionPreference = 'Stop'
function Text($b64) { [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b64)) }
$name = '__NAME__'
$exe = Text '__EXE__'
$conf = Text '__CONF__'
$p = Start-Process -FilePath $exe -ArgumentList @('/installtunnelservice', ('"' + $conf + '"')) -Wait -PassThru -WindowStyle Hidden
if ($p.ExitCode -ne 0) { exit 10 }
try {
__ROUTE__
    Set-VeldraRoute 'PersistentStore'
    $action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument '-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand __BOOT__'
    $trigger = New-ScheduledTaskTrigger -AtStartup
    $principal = New-ScheduledTaskPrincipal -UserId 'SYSTEM' -LogonType ServiceAccount -RunLevel Highest
    Register-ScheduledTask -TaskPath '\Veldra\' -TaskName $name -Action $action -Trigger $trigger -Principal $principal -Force | Out-Null
} catch {
    $code = if ("$_" -eq 'carte') { 11 } else { 12 }
    Start-Process -FilePath $exe -ArgumentList @('/uninstalltunnelservice', $name) -Wait -WindowStyle Hidden
    exit $code
}
exit 0
"#;

const REMOVE: &str = r#"$ErrorActionPreference = 'Continue'
function Text($b64) { [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($b64)) }
$name = '__NAME__'
$exe = Text '__EXE__'
foreach ($store in 'ActiveStore', 'PersistentStore') {
    Get-NetRoute -InterfaceAlias $name -DestinationPrefix '0.0.0.0/0' -PolicyStore $store -ErrorAction SilentlyContinue | Remove-NetRoute -Confirm:$false -ErrorAction SilentlyContinue
}
Unregister-ScheduledTask -TaskPath '\Veldra\' -TaskName $name -Confirm:$false -ErrorAction SilentlyContinue
$svc = 'WireGuardTunnel$' + $name
if (Get-Service -Name $svc -ErrorAction SilentlyContinue) {
    if ($exe) {
        $p = Start-Process -FilePath $exe -ArgumentList @('/uninstalltunnelservice', $name) -Wait -PassThru -WindowStyle Hidden
        if ($p.ExitCode -ne 0) { exit 10 }
    } else {
        Stop-Service -Name $svc -Force -ErrorAction SilentlyContinue
        & sc.exe delete $svc | Out-Null
    }
}
exit 0
"#;

/// Installs the tunnel service, adds the route (active and permanent)
/// and the startup task that puts it back. Exit codes: 0 good,
/// 10 WireGuard refused, 11 card never appeared, 12 route refused.
pub fn install_script(exe: &str, conf: &str, name: &str) -> Option<String> {
    if !valid_name(name) {
        return None;
    }
    let boot = format!("$name = '{name}'\n{}", route());
    Some(
        INSTALL
            .replace("__ROUTE__", &route())
            .replace("__BOOT__", &encoded_command(&boot))
            .replace("__NAME__", name)
            .replace("__EXE__", &b64(exe))
            .replace("__CONF__", &b64(conf)),
    )
}

/// Removes the route, the startup task and the tunnel service.
/// `exe` empty: WireGuard was uninstalled, the service is deleted by
/// hand if it remains.
pub fn remove_script(exe: &str, name: &str) -> Option<String> {
    valid_name(name).then(|| {
        REMOVE
            .replace("__NAME__", name)
            .replace("__EXE__", &b64(exe))
    })
}

fn route() -> String {
    ROUTE.replace("__METRIC__", &ROUTE_METRIC.to_string())
}

fn b64(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
}

/// Script for `powershell -EncodedCommand`: UTF-16 LE in base64, so
/// no quote or space to protect on the command line.
pub fn encoded_command(script: &str) -> String {
    let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONF: &str = "[Interface]\nPrivateKey = aGVsbG8=\nAddress = 10.2.0.2/32\nDNS = 10.2.0.1\nPostUp = calc.exe\nTable = auto\n\n[Peer]\nPublicKey = d29ybGQ=\nAllowedIPs = 0.0.0.0/0, ::/0\nEndpoint = 185.159.157.1:51820\n";

    #[test]
    fn sanitizes_the_file() {
        let clean = sanitize(CONF);
        assert!(clean.contains("Table = off\n"));
        assert!(!clean.contains("Table = auto"));
        assert!(!clean.to_lowercase().contains("dns"));
        assert!(!clean.contains("PostUp"));
        assert!(clean.contains("PrivateKey = aGVsbG8=\n"));
        assert!(clean.contains("AllowedIPs = 0.0.0.0/1, 128.0.0.0/1, ::/1, 8000::/1\n"));
        assert_eq!(
            super::super::wireguard::parse(&clean).unwrap().endpoint,
            "185.159.157.1"
        );
    }

    #[test]
    fn scripts_sans_injection() {
        assert!(install_script("C:\\wg.exe", "C:\\a.conf", "vwg-x'; calc").is_none());
        assert!(remove_script("", "Vwg-FR").is_none());
        let conf = "C:\\Users\\O'Brien\\AppData\\Roaming\\org.veldra.app\\wireguard\\vwg-fr.conf";
        let script = install_script(
            "C:\\Program Files\\WireGuard\\wireguard.exe",
            conf,
            "vwg-fr",
        )
        .unwrap();
        assert!(!script.contains("O'Brien"));
        assert!(script.contains(&b64(conf)));
        assert!(script.contains("-RouteMetric 9000"));
        assert!(!script.contains("__"));
        assert!(remove_script("", "vwg-fr")
            .unwrap()
            .contains("$name = 'vwg-fr'"));
    }

    #[test]
    fn encode_pour_powershell() {
        assert_eq!(encoded_command("ab"), "YQBiAA==");
    }
}
