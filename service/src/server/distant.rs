//! What the application does on the server: install or update the
//! relay, read its state and log, change its settings, start it,
//! stop it or uninstall it. No user data is put
//! on a command line: the only values sent go through
//! standard input (settings as JSON, password for `sudo`).

use std::sync::{Arc, Mutex};

use serde::Serialize;
use serde_json::Value;

use super::ssh::{self, Output, Session};
use super::{Auth, Config, Kind};
use crate::peers::PeerList;
use crate::relay::RelayConfig;
use crate::update::Updater;

/// Install and control script, installed as `veldra-relais`.
const SCRIPT: &str = include_str!("veldra-relais.sh");

/// The script as sent to the server: LF line endings only. Compiled
/// on Windows, the file may arrive as CRLF (git core.autocrlf); the \r
/// stuck to "set -eu" makes sh/dash fail ("set: Illegal option - ").
fn script_lf() -> String {
    SCRIPT.replace("\r\n", "\n")
}

/// Finds the `veldra-relais` command (user or system account).
fn relay(args: &str) -> String {
    format!(
        "R=\"$HOME/.local/bin/veldra-relais\"; [ -x \"$R\" ] || R=/usr/local/bin/veldra-relais; \
         if [ ! -x \"$R\" ]; then echo ABSENT; exit 0; fi; exec \"$R\" {args}"
    )
}

/// Long task in progress or finished (installation, uninstallation).
#[derive(Clone, Default, Serialize)]
pub struct Job {
    /// "installation" or "desinstallation".
    pub kind: &'static str,
    pub running: bool,
    pub ok: bool,
    pub steps: Vec<String>,
    /// Service upload: bytes sent / total.
    pub sent: u64,
    pub total: u64,
    pub error: Option<String>,
}

static JOB: Mutex<Option<Job>> = Mutex::new(None);

pub fn job() -> Option<Job> {
    JOB.lock().ok().and_then(|j| j.clone())
}

fn update_job(change: impl FnOnce(&mut Job)) {
    if let Ok(mut j) = JOB.lock() {
        if let Some(job) = j.as_mut() {
            change(job);
        }
    }
}

fn step(text: impl Into<String>) {
    let text = text.into();
    update_job(|j| j.steps.push(text));
}

/// Opens a session, retains the fingerprint at the first connection. All that
/// touches the session goes through the engine reserved for SSH (`ssh::runtime`).
fn open(config: &mut Config) -> Result<Session, String> {
    let secrets = super::secrets(config)?;
    let session = ssh::runtime().block_on(ssh::connect(config, &secrets))?;
    super::remember_fingerprint(config, &session.fingerprint);
    Ok(session)
}

fn run(session: &Session, command: &str, input: Option<&[u8]>) -> Result<Output, String> {
    ssh::runtime().block_on(session.run(command, input, &|_| {}))
}

fn close(session: Session) {
    ssh::runtime().block_on(session.close());
}

/// A command on the server, connection included.
fn once(command: &str, input: Option<&[u8]>) -> Result<(Config, Output), String> {
    let mut config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    let session = open(&mut config)?;
    let out = run(&session, command, input);
    close(session);
    Ok((config, out?))
}

/// The registered server, if it is a container (direct connection).
fn container() -> Option<Config> {
    super::load().filter(|c| c.kind == Kind::Direct)
}

const NOT_FOR_CONTAINER: &str =
    "Un conteneur Docker se met à jour et se supprime depuis le NAS (voir docs/DOCKER.md).";

/// Tests the connection: server system and key fingerprint.
pub fn test() -> Result<Value, String> {
    if let Some(config) = container() {
        let state = super::direct::call(ssh::runtime(), &config, "GET", "etat", None)?;
        return Ok(serde_json::json!({
            "system": "Docker",
            "machine": state["platform"],
            "user": "",
            "fingerprint": "",
            "installed": true,
        }));
    }
    let cmd = "uname -sm; (. /etc/os-release 2>/dev/null && echo \"$PRETTY_NAME\") || true; id -un";
    let (config, out) = once(cmd, None)?;
    let lines: Vec<&str> = out.stdout.lines().collect();
    Ok(serde_json::json!({
        "system": lines.get(1).copied().unwrap_or_default(),
        "machine": lines.first().copied().unwrap_or_default(),
        "user": lines.get(2).copied().unwrap_or_default(),
        "fingerprint": config.fingerprint,
        "installed": config.installed,
    }))
}

/// State of the relay (JSON of the script), or `{"installed": false}`.
pub fn state() -> Result<Value, String> {
    if let Some(config) = container() {
        let mut state = super::direct::call(ssh::runtime(), &config, "GET", "etat", None)?;
        state["installed"] = Value::Bool(true);
        state["local_build"] = veldra_core::release::current_build().into();
        return Ok(state);
    }
    let (mut config, out) = once(&relay("etat"), None)?;
    let installed = out.stdout.trim() != "ABSENT";
    if installed != config.installed {
        config.installed = installed;
        super::store(&config)?;
    }
    if !installed {
        return Ok(serde_json::json!({ "installed": false }));
    }
    if !out.ok() {
        return Err(out.error());
    }
    let mut state: Value =
        serde_json::from_str(out.stdout.trim()).map_err(|_| "Réponse illisible du relais.")?;
    state["installed"] = Value::Bool(true);
    state["local_build"] = veldra_core::release::current_build().into();
    Ok(state)
}

pub fn set_config(relay_config: &RelayConfig) -> Result<(), String> {
    let json = serde_json::to_vec(relay_config).map_err(|e| e.to_string())?;
    if let Some(config) = container() {
        return super::direct::call(ssh::runtime(), &config, "PUT", "config", Some(&json))
            .map(|_| ());
    }
    let (_, out) = once(&relay("config"), Some(&json))?;
    check(&out)
}

pub fn app_log() -> Result<String, String> {
    if let Some(config) = container() {
        let reply = super::direct::call(ssh::runtime(), &config, "GET", "journal", None)?;
        return Ok(reply["text"].as_str().unwrap_or_default().to_owned());
    }
    let (_, out) = once(&relay("journal 300"), None)?;
    Ok(out.stdout)
}

/// Ports to open in the server's firewall: for everyone (`tcp`, `udp`)
/// or for local networks and Tailscale only (`tcp_local`).
#[derive(Debug, Default, serde::Deserialize)]
pub struct FirewallPorts {
    #[serde(default)]
    pub tcp: Vec<u16>,
    #[serde(default)]
    pub udp: Vec<u16>,
    #[serde(default)]
    pub tcp_local: Vec<u16>,
}

/// Script that opens the ports in ufw or firewalld, as root, or with sudo
/// (without a password, or with the connection's, read from standard
/// input). Only numbers go into the script.
fn firewall_script(ports: &FirewallPorts) -> String {
    let list = |v: &[u16]| v.iter().map(u16::to_string).collect::<Vec<_>>().join(" ");
    format!(
        r#"TCP="{tcp}"; UDP="{udp}"; LOCAL="{local}"
IFS= read -r MDP || MDP=""
root() {{
    if [ "$(id -u)" = 0 ]; then "$@"
    elif sudo -n true 2> /dev/null; then sudo -n "$@"
    elif [ -n "$MDP" ]; then printf '%s
' "$MDP" | sudo -S -p '' "$@"
    else return 77; fi
}}
root true > /dev/null 2>&1; [ $? = 77 ] && {{ echo DROITS; exit 0; }}
if command -v ufw > /dev/null 2>&1; then
    etat=$(root ufw status 2> /dev/null)
    if printf '%s' "$etat" | grep -q "Status: active"; then
        for p in $TCP; do root ufw allow "$p/tcp" > /dev/null && echo "OUVERT $p/tcp"; done
        for p in $UDP; do root ufw allow "$p/udp" > /dev/null && echo "OUVERT $p/udp"; done
        for p in $LOCAL; do
            for n in 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10; do
                root ufw allow from "$n" to any port "$p" proto tcp > /dev/null
            done
            echo "LOCAL $p/tcp"
        done
        echo "OUTIL ufw"; exit 0
    fi
fi
if command -v firewall-cmd > /dev/null 2>&1 && firewall-cmd --state > /dev/null 2>&1; then
    for p in $TCP; do root firewall-cmd -q --permanent --add-port="$p/tcp" && echo "OUVERT $p/tcp"; done
    for p in $UDP; do root firewall-cmd -q --permanent --add-port="$p/udp" && echo "OUVERT $p/udp"; done
    for p in $LOCAL; do
        for n in 10.0.0.0/8 172.16.0.0/12 192.168.0.0/16 100.64.0.0/10; do
            root firewall-cmd -q --permanent --add-rich-rule="rule family=ipv4 source address=$n port port=$p protocol=tcp accept"
        done
        echo "LOCAL $p/tcp"
    done
    root firewall-cmd -q --reload
    echo "OUTIL firewalld"; exit 0
fi
echo AUCUN
"#,
        tcp = list(&ports.tcp),
        udp = list(&ports.udp),
        local = list(&ports.tcp_local),
    )
}

/// Opens the relay ports in the server's firewall (SSH only:
/// a NAS or a container is configured from the NAS). Answer: the tool found
/// (`ufw`, `firewalld`), `aucun`, or `droits` if administrator is needed.
pub fn open_firewall(ports: &FirewallPorts) -> Result<Value, String> {
    if container().is_some() {
        return Err(
            "Le pare-feu d'un NAS ou d'une machine Docker se règle sur cette machine.".into(),
        );
    }
    let all = ports.tcp.len() + ports.udp.len() + ports.tcp_local.len();
    if all == 0
        || all > 16
        || ports
            .tcp
            .iter()
            .chain(&ports.udp)
            .chain(&ports.tcp_local)
            .any(|p| *p == 0)
    {
        return Err("Ports invalides.".into());
    }
    let config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    let mut input = if config.auth == Auth::Password {
        secrets_for(&config)?.password.clone().into_bytes()
    } else {
        Vec::new()
    };
    input.push(b'\n');
    let (_, out) = once(&firewall_script(ports), Some(&input))?;
    use zeroize::Zeroize;
    input.zeroize();
    let lines: Vec<&str> = out.stdout.lines().map(str::trim).collect();
    let tool = if lines.contains(&"DROITS") {
        "droits"
    } else if lines.contains(&"AUCUN") {
        "aucun"
    } else if let Some(t) = lines.iter().find_map(|l| l.strip_prefix("OUTIL ")) {
        t
    } else {
        return Err(out.error());
    };
    let opened: Vec<&str> = lines
        .iter()
        .filter_map(|l| {
            l.strip_prefix("OUVERT ")
                .or_else(|| l.strip_prefix("LOCAL "))
        })
        .collect();
    Ok(serde_json::json!({ "tool": tool, "opened": opened }))
}

pub fn action(action: &str) -> Result<(), String> {
    if let Some(config) = container() {
        let body = serde_json::to_vec(&serde_json::json!({ "action": action }))
            .map_err(|e| e.to_string())?;
        return super::direct::call(ssh::runtime(), &config, "POST", "action", Some(&body))
            .map(|_| ());
    }
    let args = match action {
        "demarrer" => "demarrer",
        "arreter" => "arreter",
        "redemarrer" => "redemarrer",
        "seance" => "seance",
        "maj-verifier" => "maj verifier",
        "maj-installer" => "maj installer",
        "maj-precedente" => "maj precedente",
        _ => return Err("Action inconnue.".into()),
    };
    let (_, out) = once(&relay(args), None)?;
    check(&out)
}

/// Server key: its identity files, for the backup. Through
/// the direct connection, they arrive encrypted with the container's token.
pub fn export_keys() -> Result<veldra_core::server_key::ServerKeys, String> {
    let mut keys: veldra_core::server_key::ServerKeys = if let Some(config) = container() {
        let value = super::direct::call(ssh::runtime(), &config, "GET", "cle", None)?;
        veldra_core::server_key::open_from_transport(&value, &super::token(&config)?)
            .map_err(|e| e.to_string())?
    } else {
        let (_, out) = once(&relay("cle-export"), None)?;
        check(&out)?;
        serde_json::from_str(out.stdout.trim())
            .map_err(|_| "Ce relais est trop ancien : mettez-le à jour (Réglages › Serveur).")?
    };
    keys.host = super::load().map(|c| c.host).unwrap_or_default();
    keys.checked().map_err(|e| e.to_string())
}

/// Puts a backup of the key back on the server, which restarts.
pub fn import_keys(keys: &veldra_core::server_key::ServerKeys) -> Result<(), String> {
    if let Some(config) = container() {
        let value = veldra_core::server_key::seal_for_transport(keys, &super::token(&config)?)
            .map_err(|e| e.to_string())?;
        let body = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        return super::direct::call(ssh::runtime(), &config, "PUT", "cle", Some(&body)).map(|_| ());
    }
    let json = serde_json::to_vec(keys).map_err(|e| e.to_string())?;
    let (_, out) = once(&relay("cle-import"), Some(&json))?;
    check(&out)
}

/// Sends the server its web page account (nickname and key derived from the
/// password, never the password).
pub fn push_account(account: &veldra_core::web_account::WebAccount) -> Result<(), String> {
    let json = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    if let Some(config) = container() {
        let value =
            veldra_core::server_key::seal_bytes_for_transport(&json, &super::token(&config)?)
                .map_err(|e| e.to_string())?;
        let body = serde_json::to_vec(&value).map_err(|e| e.to_string())?;
        return super::direct::call(ssh::runtime(), &config, "PUT", "compte", Some(&body))
            .map(|_| ());
    }
    let (_, out) = once(&relay("compte"), Some(&json))?;
    check(&out)
}

/// Turns the server's web page on or off, with its access ("public",
/// "reseau", "tunnel"). The server restarts to take it; the
/// application's account is sent back to it.
pub fn set_web_page(page: &veldra_core::relay_settings::PageWeb) -> Result<(), String> {
    let page = page.clone().sanitized();
    if !page.active || !page.tunnel() {
        super::tunnel::close();
    }
    let json = serde_json::to_vec(&page).map_err(|e| e.to_string())?;
    if let Some(config) = container() {
        if page.tunnel() {
            return Err("Pas de tunnel SSH vers un conteneur : choisissez « Internet » ou « Réseau local ».".into());
        }
        super::direct::call(ssh::runtime(), &config, "PUT", "pageweb", Some(&json))?;
    } else {
        let (_, out) = once(&relay("page-web"), Some(&json))?;
        if out.stderr.contains("commande inconnue") {
            return Err("Ce relais est trop ancien : mettez-le à jour (bouton « Mettre à jour » plus haut), puis réessayez.".into());
        }
        check(&out)?;
    }
    if page.active {
        if let Some(account) = super::account::local() {
            push_account(&account)?;
        }
    }
    Ok(())
}

/// Address to open for the server's web page, from its state: through the
/// SSH tunnel (opened here if needed), or directly.
pub fn web_page_url() -> Result<String, String> {
    let config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    let state = state()?;
    let port = state["page_web"]
        .as_u64()
        .and_then(|p| u16::try_from(p).ok())
        .ok_or("La page web du serveur est coupée.")?;
    let host = if config.host.contains(':') {
        format!("[{}]", config.host)
    } else {
        config.host.clone()
    };
    Ok(match state["page_web_acces"].as_str() {
        Some("tunnel") => format!("http://localhost:{}/", super::tunnel::open(port)?),
        Some("public") => format!("https://{host}:{port}/"),
        _ => format!("http://{host}:{port}/"),
    })
}

/// Relay Torznab: `etat`, `cle` (new key), `lan-oui`, `lan-non`.
pub fn torznab(action: &str) -> Result<Value, String> {
    let action = match action {
        "etat" | "cle" | "lan-oui" | "lan-non" => action,
        _ => return Err("Action Torznab inconnue.".into()),
    };
    if let Some(config) = container() {
        let body = serde_json::to_vec(&serde_json::json!({ "action": action }))
            .map_err(|e| e.to_string())?;
        return super::direct::call(ssh::runtime(), &config, "POST", "torznab", Some(&body));
    }
    let (_, out) = once(&relay(&format!("torznab {action}")), None)?;
    check(&out)?;
    serde_json::from_str(out.stdout.trim()).map_err(|_| {
        "Ce relais est trop ancien pour Torznab : mettez-le à jour (Réglages › Serveur).".into()
    })
}

fn check(out: &Output) -> Result<(), String> {
    match out.stdout.trim() {
        "ABSENT" => Err("Le relais n'est pas installé sur ce serveur.".into()),
        _ if out.ok() => Ok(()),
        _ => Err(out.error()),
    }
}

/// Starts a long task in its own thread; refused if another is running.
fn spawn_job(
    kind: &'static str,
    work: impl FnOnce() -> Result<(), String> + Send + 'static,
) -> Result<(), String> {
    {
        let mut j = JOB.lock().map_err(|_| "occupé")?;
        if j.as_ref().is_some_and(|j| j.running) {
            return Err("Une opération est déjà en cours sur le serveur.".into());
        }
        *j = Some(Job {
            kind,
            running: true,
            ..Job::default()
        });
    }
    std::thread::Builder::new()
        .name("serveur".into())
        .spawn(move || {
            let result = work();
            update_job(|j| {
                j.running = false;
                j.ok = result.is_ok();
                j.error = result.err();
            });
        })
        .map(|_| ())
        .map_err(|e| e.to_string())
}

/// Installs the relay, or puts it back to the version of this PC if it is already there.
pub fn install(
    rt: tokio::runtime::Handle,
    updater: Arc<Updater>,
    peers: PeerList,
) -> Result<(), String> {
    let mut config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    if config.kind == Kind::Direct {
        return Err(NOT_FOR_CONTAINER.into());
    }
    spawn_job("installation", move || {
        step("Connexion au serveur…");
        let session = open(&mut config)?;
        let find = |platform: &str| binary_for(&rt, platform, &updater, &peers);
        let result = install_on(&session, &config, &find);
        close(session);
        result?;
        config.installed = true;
        super::store(&config)
    })
}

fn install_on(
    session: &Session,
    config: &Config,
    find: &dyn Fn(&str) -> Result<std::path::PathBuf, String>,
) -> Result<(), String> {
    let out = run(session, "uname -sm", None)?;
    let platform = platform_of(out.stdout.trim())?;
    step(format!("Serveur {platform} joint."));
    let binary = find(&platform)?;
    let bytes =
        std::fs::read(&binary).map_err(|e| format!("Service introuvable sur ce PC : {e}"))?;
    let total = bytes.len() as u64;
    update_job(|j| j.total = total);
    step("Envoi du service Veldra Mesh…");
    let upload = "umask 077; cat > \"$HOME/.veldra-relais-envoi\"";
    let out = ssh::runtime()
        .block_on(session.run(upload, Some(&bytes), &|sent| update_job(|j| j.sent = sent)))?;
    if !out.ok() {
        return Err(format!("Envoi refusé par le serveur : {}", out.error()));
    }
    let out = run(
        session,
        "umask 077; cat > \"$HOME/.veldra-relais.sh\"",
        Some(script_lf().as_bytes()),
    )?;
    if !out.ok() {
        return Err(out.error());
    }
    step("Installation du service…");
    // The password is only used for "sudo loginctl enable-linger" if needed.
    let mut password = Vec::new();
    let mut cmd =
        "sh \"$HOME/.veldra-relais.sh\" installer \"$HOME/.veldra-relais-envoi\"".to_owned();
    if config.auth == Auth::Password {
        cmd = format!("RELAIS_MDP_STDIN=1 {cmd}");
        password = secrets_for(config)?.password.clone().into_bytes();
        password.push(b'\n');
    }
    let out = run(
        session,
        &cmd,
        (!password.is_empty()).then_some(password.as_slice()),
    );
    {
        use zeroize::Zeroize;
        password.zeroize();
    }
    let out = out?;
    for line in out.stdout.lines().filter_map(|l| l.strip_prefix("ETAPE ")) {
        step(explain(line));
    }
    if !out.ok() {
        return Err(out.error());
    }
    step("Relais installé et démarré.");
    Ok(())
}

#[cfg(not(test))]
fn secrets_for(config: &Config) -> Result<super::Secrets, String> {
    super::secrets(config)
}

/// Trials: secrets given by the environment, without keychain.
#[cfg(test)]
fn secrets_for(_: &Config) -> Result<super::Secrets, String> {
    Ok(tests::env_secrets())
}

/// Script lines translated when they ask for an action.
fn explain(line: &str) -> String {
    match line {
        "AVERTISSEMENT linger" => "Attention : le relais s'arrêtera à la déconnexion. \
            Sur le serveur, en root : loginctl enable-linger <identifiant>."
            .into(),
        "AVERTISSEMENT loginctl absent" => {
            "Attention : loginctl est absent, le relais peut s'arrêter à la déconnexion.".into()
        }
        other => other.to_owned(),
    }
}

fn platform_of(uname: &str) -> Result<String, String> {
    let mut parts = uname.split_whitespace();
    let (os, arch) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
    if os != "Linux" {
        return Err(format!(
            "Système non pris en charge : {os} (Debian, Ubuntu… requis)."
        ));
    }
    let arch = match arch {
        "x86_64" | "amd64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        other => return Err(format!("Processeur non pris en charge : {other}.")),
    };
    Ok(format!("linux-{arch}"))
}

/// The service to send: this PC's if it runs on the same system,
/// otherwise the latest published version's, requested from the other Veldra instances.
fn binary_for(
    rt: &tokio::runtime::Handle,
    platform: &str,
    updater: &Updater,
    peers: &PeerList,
) -> Result<std::path::PathBuf, String> {
    if platform == veldra_core::release::platform() {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let own = exe.with_file_name("veldrad");
        return Ok(if own.is_file() { own } else { exe });
    }
    step(format!(
        "Recherche du service pour {platform} sur le réseau…"
    ));
    rt.block_on(updater.package_file(platform, "veldrad", peers))
}

pub fn uninstall(with_data: bool) -> Result<(), String> {
    let mut config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    if config.kind == Kind::Direct {
        return Err(NOT_FOR_CONTAINER.into());
    }
    spawn_job("desinstallation", move || {
        step("Connexion au serveur…");
        let session = open(&mut config)?;
        let args = if with_data {
            "desinstaller --donnees"
        } else {
            "desinstaller"
        };
        let out = run(&session, &relay(args), None);
        close(session);
        let out = out?;
        for line in out.stdout.lines().filter_map(|l| l.strip_prefix("ETAPE ")) {
            step(line);
        }
        if out.stdout.trim() != "ABSENT" && !out.ok() {
            return Err(out.error());
        }
        config.installed = false;
        super::store(&config)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_is_sent_without_crlf() {
        assert!(!script_lf().contains('\r'));
        assert!(script_lf().starts_with("#!/bin/sh\n"));
    }

    #[test]
    fn firewall_script_has_only_numbers() {
        let ports = FirewallPorts {
            tcp: vec![47812, 47813],
            udp: vec![47814],
            tcp_local: vec![47811],
        };
        let script = firewall_script(&ports);
        assert!(script.starts_with("TCP=\"47812 47813\"; UDP=\"47814\"; LOCAL=\"47811\"\n"));
        assert!(script.contains("echo AUCUN"));
    }

    #[test]
    fn platforms_are_read() {
        assert_eq!(platform_of("Linux x86_64").unwrap(), "linux-x86_64");
        assert_eq!(platform_of("Linux aarch64").unwrap(), "linux-aarch64");
        assert!(platform_of("FreeBSD amd64").is_err());
        assert!(platform_of("Linux armv7l").is_err());
    }

    pub fn env_secrets() -> super::super::Secrets {
        super::super::Secrets {
            password: std::env::var("VELDRA_TEST_SSH_PASSWORD").unwrap_or_default(),
            key: String::new(),
            passphrase: None,
        }
    }

    /// Real installation on a trial server (Ubuntu/Debian container
    /// with systemd and sshd). Run by hand only:
    /// VELDRA_TEST_SSH=host:port:user VELDRA_TEST_SSH_PASSWORD=…
    /// VELDRA_TEST_BINAIRE=target/release/veldrad cargo test -- --ignored real_server
    #[test]
    #[ignore]
    fn real_server() {
        let target = std::env::var("VELDRA_TEST_SSH").expect("VELDRA_TEST_SSH");
        let mut parts = target.split(':');
        let config = Config {
            id: "c1".into(),
            name: String::new(),
            kind_choice: Default::default(),
            last_ok: None,
            kind: super::super::Kind::Ssh,
            host: parts.next().unwrap().into(),
            port: parts.next().unwrap().parse().unwrap(),
            username: parts.next().unwrap().into(),
            auth: Auth::Password,
            fingerprint: String::new(),
            installed: false,
        };
        let binary = std::path::PathBuf::from(std::env::var("VELDRA_TEST_BINAIRE").unwrap());
        let secrets = env_secrets();
        let session = ssh::runtime()
            .block_on(ssh::connect(&config, &secrets))
            .unwrap();
        println!("fingerprint {}", session.fingerprint);
        *JOB.lock().unwrap() = Some(Job::default());
        let result = install_on(&session, &config, &|_| Ok(binary.clone()));
        println!("{:#?}", job().unwrap().steps);
        result.unwrap();
        for cmd in ["etat", "journal 20"] {
            let out = run(&session, &relay(cmd), None).unwrap();
            println!("{cmd} ({}): {}\n{}", out.code, out.stdout, out.stderr);
            assert!(out.ok());
        }
        let mut relay_config: RelayConfig = {
            let out = run(&session, &relay("etat"), None).unwrap();
            let v: Value = serde_json::from_str(out.stdout.trim()).unwrap();
            serde_json::from_value(v["config"].clone()).unwrap()
        };
        relay_config.cache_limit_mb = 2048;
        let json = serde_json::to_vec(&relay_config).unwrap();
        let out = run(&session, &relay("config"), Some(&json)).unwrap();
        println!("config: {} {}", out.stdout, out.stderr);
        assert!(out.ok());
        let out = run(&session, &relay("etat"), None).unwrap();
        assert!(
            out.stdout.contains("\"cache_limit_mb\":2048"),
            "{}",
            out.stdout
        );
        close(session);
    }

    #[test]
    fn script_errors_are_readable() {
        let out = Output {
            code: 1,
            stdout: "ETAPE x\n".into(),
            stderr: "ERREUR systemd est requis\n".into(),
        };
        assert_eq!(out.error(), "systemd est requis");
    }
}
