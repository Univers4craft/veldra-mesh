//! Tunnels WireGuard sous Windows, confiés au client officiel « WireGuard
//! pour Windows » (`wireguard.exe`), réglés pour ne servir **qu'à Veldra
//! Mesh**. Veldra ne télécharge ni n'installe jamais WireGuard lui-même.
//!
//! Import :
//! - une copie assainie du `.conf` (`Table = off`, sans `DNS`, voir
//!   `wireguard_windows_scripts::sanitize`) est écrite dans
//!   `<données de Veldra>\wireguard\vwg-….conf`, dans le profil de
//!   l'utilisateur. Elle doit rester là : le service du tunnel la relit à
//!   chaque démarrage ;
//! - une seule demande d'autorisation administrateur (UAC) lance un
//!   PowerShell élevé qui installe le service du tunnel
//!   (`wireguard.exe /installtunnelservice`), lequel démarre ensuite avec
//!   Windows, puis ajoute la route décrite ci-dessous.
//!
//! Routage, sans toucher au reste du PC :
//! - avec `Table = off`, WireGuard n'ajoute aucune route : rien ne passe par
//!   le tunnel ;
//! - Windows suit le « modèle d'hôte fort » : un paquet qui part d'une
//!   adresse sort par la carte qui porte cette adresse, et seulement si une
//!   route passe par elle. Sans route, les sockets de Veldra liées à
//!   l'adresse du tunnel (voir `vpn::bind_ip`) échouent : rien ne fuit ;
//! - on ajoute donc une route par défaut sur la carte du tunnel, de
//!   métrique 9000. Le trafic ordinaire garde la vraie route par défaut,
//!   de métrique bien plus basse ; les sockets liées à l'adresse du tunnel,
//!   elles, ne peuvent prendre que la route de leur carte : le tunnel ;
//! - la route est ajoutée tout de suite et en mémoire permanente
//!   (`PersistentStore`). Comme WireGuard peut vider les routes de sa carte
//!   en la remontant, une tâche planifiée (SYSTEM, au démarrage) la remet
//!   au besoin. Pas de `PostUp` : WireGuard ne l'exécute que si une clé de
//!   registre dangereuse est posée.
//!
//! Ni adresse IP ni clé n'est jamais écrite dans les journaux.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::process::Stdio;

use super::wireguard::{parse, write_private, Parsed, Tunnel, MAX_FILE, PREFIX};
use super::wireguard_windows_scripts::{
    encoded_command, install_script, remove_script, sanitize, valid_name,
};

/// Page officielle de téléchargement de WireGuard.
pub const DOWNLOAD: &str = "https://www.wireguard.com/install/";
/// Le temps d'accepter la demande d'autorisation et de monter le tunnel.
const ELEVATED_WAIT_MS: u32 = 4 * 60 * 1000;
/// `sc start` : le service tourne déjà.
const ALREADY_RUNNING: i32 = 1056;

fn exe() -> Option<PathBuf> {
    ["ProgramW6432", "ProgramFiles"]
        .into_iter()
        .filter_map(std::env::var_os)
        .map(|dir| PathBuf::from(dir).join("WireGuard").join("wireguard.exe"))
        .find(|path| path.is_file())
}

/// WireGuard pour Windows est installé sur ce PC.
pub fn installed() -> bool {
    exe().is_some()
}

fn conf_dir() -> PathBuf {
    veldra_core::paths::data_dir().join("wireguard")
}

fn conf_path(name: &str) -> PathBuf {
    conf_dir().join(format!("{name}.conf"))
}

/// Tunnels importés : les copies de `.conf` gardées par Veldra. Un tunnel
/// est actif quand sa carte existe et a reçu son adresse.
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

/// Écrit la copie assainie et installe le tunnel (une demande UAC).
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

/// Le service du tunnel démarre avec Windows. S'il est arrêté, on tente de
/// le relancer ; sans droits administrateur, Windows peut refuser.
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

/// Supprime un tunnel de Veldra : service, route, tâche (une demande UAC),
/// puis la copie du fichier.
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

/// Lance `script` dans un PowerShell élevé : Windows affiche une seule
/// demande d'autorisation (verbe `runas` de ShellExecuteEx). Renvoie le
/// code de sortie du script.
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
    // SAFETY : les chaînes vivent jusqu'à la fin de la fonction, `info` est
    // initialisée, et le processus obtenu est fermé ci-dessous.
    unsafe {
        // Rattachée à la fenêtre au premier plan (celle de Veldra), la
        // demande d'autorisation s'affiche devant au lieu de clignoter.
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
