//! WireGuard tunnels on Windows, entrusted to the official "WireGuard
//! for Windows" client (`wireguard.exe`), set up to serve **only Veldra
//! Mesh**. Veldra never downloads or installs WireGuard itself.
//!
//! Import:
//! - a sanitized copy of the `.conf` (`Table = off`, without `DNS`, see
//!   `wireguard_windows_scripts::sanitize`) is written to
//!   `<Veldra data>\wireguard\vwg-….conf`, in the user's
//!   profile. It must stay there: the tunnel service re-reads it at
//!   each startup;
//! - a single administrator authorization request (UAC) launches an
//!   elevated PowerShell that installs the tunnel service
//!   (`wireguard.exe /installtunnelservice`), which then starts with
//!   Windows, then adds the route described below.
//!
//! Routing, without touching the rest of the PC:
//! - with `Table = off`, WireGuard adds no route: nothing goes through
//!   the tunnel;
//! - Windows follows the "strong host model": a packet leaving from an
//!   address goes out through the card that carries this address, and only if a
//!   route goes through it. Without a route, Veldra's sockets bound to
//!   the tunnel address (see `vpn::bind_ip`) fail: nothing leaks;
//! - we therefore add a default route on the tunnel's card, with
//!   metric 9000. Ordinary traffic keeps the real default route,
//!   with a much lower metric; the sockets bound to the tunnel address,
//!   on the other hand, can only take their card's route: the tunnel;
//! - the route is added right away and in permanent memory
//!   (`PersistentStore`). As WireGuard may flush its card's routes
//!   when bringing it back up, a scheduled task (SYSTEM, at startup) puts it
//!   back if needed. No `PostUp`: WireGuard only runs it if a dangerous
//!   registry key is set.
//!
//! No IP address or key is ever written to the logs.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Stdio;

use super::wireguard::{parse, write_private, Parsed, Tunnel, MAX_FILE, PREFIX};
use super::wireguard_windows_scripts::{
    encoded_command, install_script, remove_script, sanitize, valid_name,
};

/// Official WireGuard download page.
pub const DOWNLOAD: &str = "https://www.wireguard.com/install/";
/// The time to accept the authorization request and bring the tunnel up.
const ELEVATED_WAIT_MS: u32 = 4 * 60 * 1000;
/// `sc start`: the service is already running.
const ALREADY_RUNNING: i32 = 1056;

fn exe() -> Option<PathBuf> {
    ["ProgramW6432", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("WireGuard").join("wireguard.exe"))
        .find(|path| path.is_file())
}

/// WireGuard for Windows is installed on this PC.
pub fn installed() -> bool {
    exe().is_some()
}

fn conf_dir() -> PathBuf {
    veldra_core::paths::data_dir().join("wireguard")
}

fn conf_path(name: &str) -> PathBuf {
    conf_dir().join(format!("{name}.conf"))
}

/// Imported tunnels: the `.conf` copies kept by Veldra. A tunnel
/// is active when its card exists and has received its address.
pub fn list() -> Vec<Tunnel> {
    let Ok(entries) = std::fs::read_dir(conf_dir()) else {
        return Vec::new();
    };
    let cards = super::cards();
    let mut tunnels: Vec<Tunnel> = entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension()? != "conf" || entry.metadata().ok()?.len() > MAX_FILE {
                return None;
            }
            let name = path.file_stem()?.to_str()?.to_owned();
            if !name.starts_with(PREFIX) {
                return None;
            }
            let parsed = parse(&std::fs::read_to_string(&path).ok()?).ok()?;
            Some(Tunnel {
                active: cards.iter().any(|(n, ip)| *n == name && ip.is_some()),
                interface: name,
                endpoint: parsed.endpoint,
            })
        })
        .collect();
    tunnels.sort_by(|a, b| a.interface.cmp(&b.interface));
    tunnels
}

fn missing() -> String {
    format!(
        "WireGuard pour Windows n'est pas installé. Installez-le depuis la page officielle {DOWNLOAD} puis importez de nouveau le fichier."
    )
}

/// Writes the sanitized copy and installs the tunnel (one UAC request).
pub fn install(name: &str, text: &str, _parsed: &Parsed) -> Result<(), String> {
    let exe = exe().ok_or_else(missing)?;
    if !valid_name(name) {
        return Err("Nom de tunnel invalide.".into());
    }
    std::fs::create_dir_all(conf_dir())
        .map_err(|_| "Dossier des tunnels indisponible.".to_owned())?;
    let path = conf_path(name);
    write_private(&path, &sanitize(text))?;
    let script = install_script(&exe.to_string_lossy(), &path.to_string_lossy(), name)
        .ok_or_else(|| "Nom de tunnel invalide.".to_owned())?;
    let result = match run_elevated(&script) {
        Ok(0) => Ok(()),
        Ok(10) => Err("WireGuard a refusé d'installer le tunnel.".into()),
        Ok(11) => {
            Err("Le tunnel n'a pas démarré : vérifiez le fichier de votre fournisseur.".into())
        }
        Ok(12) => Err("Windows a refusé la route du tunnel ; rien n'a été gardé.".into()),
        Ok(_) => Err("L'installation du tunnel a échoué.".into()),
        Err(e) => Err(e),
    };
    if result.is_err() {
        let _ = std::fs::remove_file(&path);
    }
    result
}

/// The tunnel service starts with Windows. If it is stopped, we try to
/// restart it; without administrator rights, Windows may refuse.
pub fn up(name: &str) -> Result<(), String> {
    if !valid_name(name) {
        return Err("Ce tunnel n'est pas géré par Veldra.".into());
    }
    if !conf_path(name).is_file() {
        return Err("Tunnel introuvable.".into());
    }
    let status = veldra_core::process::command("sc")
        .args(["start", &format!("WireGuardTunnel${name}")])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|_| "Gestionnaire de services introuvable.".to_owned())?;
    match status.code() {
        Some(0) | Some(ALREADY_RUNNING) => Ok(()),
        _ => Err("tunnel arrêté ; Windows le relancera au prochain démarrage du PC".into()),
    }
}

/// Removes a Veldra tunnel: service, route, task (one UAC request),
/// then the copy of the file.
pub fn remove(name: &str) -> Result<(), String> {
    if !valid_name(name) || !list().iter().any(|t| t.interface == name) {
        return Err("Tunnel introuvable.".into());
    }
    let exe = exe()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let script = remove_script(&exe, name).ok_or_else(|| "Tunnel introuvable.".to_owned())?;
    match run_elevated(&script)? {
        0 => std::fs::remove_file(conf_path(name))
            .map_err(|_| "Fichier du tunnel impossible à effacer.".to_owned()),
        _ => Err("WireGuard a refusé de supprimer le tunnel.".into()),
    }
}

/// Launches `script` in an elevated PowerShell: Windows shows a single
/// authorization request (`runas` verb of ShellExecuteEx). Returns the
/// exit code of the script.
fn run_elevated(script: &str) -> Result<u32, String> {
    use windows_sys::Win32::Foundation::{
        CloseHandle, GetLastError, ERROR_CANCELLED, WAIT_OBJECT_0,
    };
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS,
        SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SW_HIDE};

    let system = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let powershell = PathBuf::from(system).join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let params = format!(
        "-NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -EncodedCommand {}",
        encoded_command(script)
    );
    let verb = wide(OsStr::new("runas"));
    let file = wide(powershell.as_os_str());
    let params = wide(OsStr::new(&params));

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb.as_ptr(),
        lpFile: file.as_ptr(),
        lpParameters: params.as_ptr(),
        nShow: SW_HIDE,
        ..Default::default()
    };
    // SAFETY: the strings live until the end of the function, `info` is
    // initialized, and the resulting process is closed below.
    unsafe {
        // Attached to the foreground window (Veldra's), the
        // authorization request shows in front instead of blinking.
        info.hwnd = GetForegroundWindow();
        if ShellExecuteExW(&mut info) == 0 {
            return Err(if GetLastError() == ERROR_CANCELLED {
                "Autorisation refusée : Windows demande l'accord d'un administrateur pour régler le tunnel.".into()
            } else {
                "Impossible de demander l'autorisation administrateur.".into()
            });
        }
        if info.hProcess.is_null() {
            return Err("Impossible de suivre l'installation du tunnel.".into());
        }
        let waited = WaitForSingleObject(info.hProcess, ELEVATED_WAIT_MS);
        let mut code = 1u32;
        let read = GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        if waited != WAIT_OBJECT_0 || read == 0 {
            return Err("Le réglage du tunnel prend trop de temps.".into());
        }
        Ok(code)
    }
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain(std::iter::once(0)).collect()
}
