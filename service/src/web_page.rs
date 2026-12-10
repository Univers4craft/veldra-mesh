//! Web page of a Docker or NAS server (port 47821, local network only).
//!
//! It is the same interface as the application (app/ui files embedded in
//! the service at build time), plugged into this server's service. One
//! logs in with the application account: nickname and password
//! taken over automatically (see `veldra_core::compte_web`), changed only
//! in the application. The password never goes over the network: the
//! browser proves it knows it by answering a challenge.
//!
//! Turned on or off from the application (Settings › Server), with three
//! accesses (see `relais_reglages::PageWeb`):
//!
//! - "public": HTTPS on all addresses (certificate specific to the
//!   server, created once, fingerprint shown in the application). The
//!   encryption is done by a small TLS relay (`tls`) in front of the internal
//!   HTTP server, which only listens on 127.0.0.1. Shorter sessions,
//!   `Secure` cookie, attempts limited per address and in total.
//! - "reseau": HTTP, local network and Tailscale only (192.168…, 10…,
//!   172.16-31…, 100.64…); any other address is refused.
//! - "tunnel": HTTP on 127.0.0.1 only; the application opens it through
//!   an SSH tunnel (`http://localhost:…` link on the PC).

use std::collections::HashMap;
use std::io::Read;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};

mod tls;
use veldra_core::web_account::WebAccount;
use veldra_core::{fsutil, local_api, paths};

mod interface {
    include!(concat!(env!("OUT_DIR"), "/interface.rs"));

    /// Content of an interface file (`js/app.js`…).
    pub fn file(name: &str) -> Option<&'static [u8]> {
        FILES
            .iter()
            .find(|(n, _, _)| *n == name)
            .map(|(_, at, len)| &BLOB[*at..*at + *len])
    }
}

pub const DEFAULT_PORT: u16 = 47_821;
const ACCOUNT_FILE: &str = "compte-web.json";
const COOKIE: &str = "veldra_web";
/// Session: 12 hours, or 30 days with "Stay signed in". Public
/// page: 2 hours, or 7 days.
const SESSION: Duration = Duration::from_secs(12 * 3600);
const SESSION_LONG: Duration = Duration::from_secs(30 * 24 * 3600);
const SESSION_PUBLIC: Duration = Duration::from_secs(2 * 3600);
const SESSION_PUBLIC_LONG: Duration = Duration::from_secs(7 * 24 * 3600);
/// Public page: beyond this many failures in total (all addresses) in
/// 10 minutes, no more attempts are accepted until the pause ends.
const MAX_FAILS_ALL: u32 = 30;
const CHALLENGE_LIFE: Duration = Duration::from_secs(120);
/// Failures allowed per address before a 10-minute pause.
const MAX_FAILS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(600);
const MAX_BODY: u64 = 8 * 1024 * 1024;
/// Service routes that the web page never opens: files of the PC that
/// serves the page (VPN tunnels), creator key, countersignature.
const DENIED: &[&str] = &[
    "/v1/vpn/wireguard",
    "/v1/maj/createur",
    "/v1/maj/contresigner",
];

/// Port given by `VELDRA_PAGE_WEB` (number, or 1 for 47821, 0 to
/// turn it off), initial setting of a Docker container.
fn env_port() -> Option<u16> {
    let raw = std::env::var("VELDRA_PAGE_WEB").ok()?;
    match raw.trim() {
        "" | "0" | "non" | "no" | "false" => None,
        "1" | "oui" | "yes" | "true" => Some(DEFAULT_PORT),
        p => p.parse().ok().filter(|p| *p >= 1024),
    }
}

/// Access to the web page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    Public,
    Network,
    Tunnel,
}

impl Access {
    pub fn name(self) -> &'static str {
        match self {
            Access::Public => "public",
            Access::Network => "reseau",
            Access::Tunnel => "tunnel",
        }
    }
}

/// Port of the web page, if it is on. The setting chosen in
/// the application takes precedence over the environment. Only on a relay.
pub fn port() -> Option<u16> {
    mode().map(|(port, _)| port)
}

/// Chosen access (nothing if the page is off).
pub fn access() -> Option<&'static str> {
    mode().map(|(_, a)| a.name())
}

/// Port and access, from the application setting, otherwise from
/// the environment (Docker container: local network, as before).
pub fn mode() -> Option<(u16, Access)> {
    let port = env_port().unwrap_or(DEFAULT_PORT);
    match veldra_core::settings::Settings::load().page_web {
        Some(p) if !p.active => None,
        Some(p) => Some((
            port,
            match p.access.as_str() {
                "tunnel" => Access::Tunnel,
                "reseau" => Access::Network,
                _ => Access::Public,
            },
        )),
        None => env_port().map(|port| (port, Access::Network)),
    }
}

/// Access of the running page (fixed at service startup).
fn running() -> &'static OnceLock<Access> {
    static A: OnceLock<Access> = OnceLock::new();
    &A
}

fn public() -> bool {
    running().get() == Some(&Access::Public)
}

/// Setting requested by the application; returns the port and access that
/// follow from it (the service then restarts to take them).
pub fn configure(
    page: veldra_core::relay_settings::PageWeb,
) -> std::io::Result<Option<(u16, Access)>> {
    let mut settings = veldra_core::settings::Settings::load();
    settings.page_web = Some(page.sanitized());
    settings.save()?;
    Ok(mode())
}

/// SHA-256 fingerprint of the HTTPS certificate (public access), so that
/// the user recognizes their server in the browser warning.
pub fn certificate_fingerprint() -> Option<String> {
    tls::fingerprint()
}

// --- Account -----------------------------------------------------------------

fn account_path() -> std::path::PathBuf {
    paths::data_dir().join(ACCOUNT_FILE)
}

pub fn account() -> Option<WebAccount> {
    let raw = std::fs::read(account_path()).ok()?;
    serde_json::from_slice::<WebAccount>(&raw)
        .ok()
        .filter(WebAccount::valid)
}

/// Account sent by the application. Another password or another
/// nickname closes the open sessions.
pub fn set_account(account: &WebAccount) -> Result<(), String> {
    if !account.valid() {
        return Err("Compte de la page web invalide.".into());
    }
    if self::account().as_ref() == Some(account) {
        return Ok(());
    }
    let raw = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    fsutil::write_private(&account_path(), &raw)
        .map_err(|e| format!("Compte de la page web non enregistré : {e}"))?;
    sessions().lock().unwrap_or_else(|e| e.into_inner()).clear();
    eprintln!(
        "page web : compte de {} reçu de l'application",
        account.pseudo
    );
    Ok(())
}

// --- Sessions, challenges, failures ----------------------------------------

fn sessions() -> &'static Mutex<HashMap<String, Instant>> {
    static S: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    S.get_or_init(Mutex::default)
}

fn challenges() -> &'static Mutex<HashMap<String, Instant>> {
    static C: OnceLock<Mutex<HashMap<String, Instant>>> = OnceLock::new();
    C.get_or_init(Mutex::default)
}

fn fails() -> &'static Mutex<HashMap<IpAddr, (u32, Instant)>> {
    static F: OnceLock<Mutex<HashMap<IpAddr, (u32, Instant)>>> = OnceLock::new();
    F.get_or_init(Mutex::default)
}

fn random_hex() -> String {
    use rand_core::{OsRng, RngCore};
    let mut b = [0u8; 32];
    OsRng.fill_bytes(&mut b);
    hex::encode(b)
}

fn new_challenge() -> String {
    let c = random_hex();
    let mut all = challenges().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    all.retain(|_, at| now.duration_since(*at) < CHALLENGE_LIFE);
    if all.len() > 200 {
        all.clear();
    }
    all.insert(c.clone(), now);
    c
}

/// A challenge is used only once.
fn take_challenge(c: &str) -> bool {
    challenges()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(c)
        .is_some_and(|at| at.elapsed() < CHALLENGE_LIFE)
}

fn locked_out(ip: IpAddr) -> bool {
    let mut all = fails().lock().unwrap_or_else(|e| e.into_inner());
    if public() {
        let now = Instant::now();
        let recent: u32 = all
            .values()
            .filter(|(_, at)| now.duration_since(*at) < LOCKOUT)
            .map(|(n, _)| *n)
            .sum();
        if recent >= MAX_FAILS_ALL {
            return true;
        }
    }
    match all.get(&ip) {
        Some((n, at)) if at.elapsed() >= LOCKOUT => {
            let _ = n;
            all.remove(&ip);
            false
        }
        Some((n, _)) => *n >= MAX_FAILS,
        None => false,
    }
}

fn record_fail(ip: IpAddr) {
    let mut all = fails().lock().unwrap_or_else(|e| e.into_inner());
    if all.len() > 10_000 {
        all.retain(|_, (_, at)| at.elapsed() < LOCKOUT);
    }
    let entry = all.entry(ip).or_insert((0, Instant::now()));
    entry.0 += 1;
    entry.1 = Instant::now();
}

fn session_of(request: &Request) -> Option<String> {
    let cookies = request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Cookie"))?
        .value
        .as_str()
        .to_owned();
    let id = cookies
        .split(';')
        .filter_map(|c| c.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE)
        .map(|(_, v)| v.to_owned())?;
    let mut all = sessions().lock().unwrap_or_else(|e| e.into_inner());
    let now = Instant::now();
    all.retain(|_, until| *until > now);
    all.contains_key(&id).then_some(id)
}

// --- Server ------------------------------------------------------------------

/// Starts the web page, if it is requested (relay only).
pub fn start() {
    let Some((port, access)) = mode() else { return };
    let _ = running().set(access);
    // Public access: the HTTP server only listens on 127.0.0.1 (port
    // chosen by the system), behind the TLS relay.
    let inner = match access {
        Access::Public | Access::Tunnel => SocketAddr::new(
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            if access == Access::Tunnel { port } else { 0 },
        ),
        Access::Network => SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port),
    };
    let server = match Server::http(inner) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("web page: port {port} unavailable: {e}");
            return;
        }
    };
    if access == Access::Public {
        let Some(inner) = server.server_addr().to_ip() else {
            return;
        };
        if let Err(e) = tls::start(port, inner) {
            eprintln!("web page: HTTPS impossible on port {port}: {e}");
            return;
        }
    }
    eprintln!(
        "page web : {}{}",
        match access {
            Access::Public => format!(
                "https://<adresse du serveur>:{port} (publique, certificat {})",
                tls::fingerprint().unwrap_or_default()
            ),
            Access::Tunnel => format!("127.0.0.1:{port}, ouverte par l'application (tunnel SSH)"),
            Access::Network =>
                format!("http://<adresse locale du serveur>:{port} (réseau local seulement)"),
        },
        if interface::FILES.is_empty() {
            " — interface absente de cette compilation"
        } else {
            ""
        }
    );
    let server = std::sync::Arc::new(server);
    for i in 0..4 {
        let server = server.clone();
        let _ = std::thread::Builder::new()
            .name(format!("page-web-{i}"))
            .spawn(move || {
                for request in server.incoming_requests() {
                    handle(request);
                }
            });
    }
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn send(request: Request, status: u16, kind: &str, body: Vec<u8>, extra: Vec<Header>) {
    let mut resp = Response::from_data(body)
        .with_status_code(status)
        .with_header(header("Content-Type", kind))
        .with_header(header("X-Frame-Options", "DENY"))
        .with_header(header("X-Content-Type-Options", "nosniff"))
        .with_header(header("Referrer-Policy", "no-referrer"))
        .with_header(header("Cache-Control", "no-store"));
    for h in extra {
        resp = resp.with_header(h);
    }
    let _ = request.respond(resp);
}

fn send_json(request: Request, status: u16, value: &Value, extra: Vec<Header>) {
    send(
        request,
        status,
        "application/json",
        value.to_string().into_bytes(),
        extra,
    );
}

fn error(request: Request, status: u16, message: &str) {
    send_json(request, status, &json!({ "error": message }), Vec::new());
}

fn handle(mut request: Request) {
    let from = request.remote_addr().copied();
    let ip = match from {
        // Public access: the connection comes from the TLS relay, which noted
        // the browser's real address.
        Some(a) if public() => match tls::client_of(a) {
            Some(ip) => ip,
            None => return error(request, 403, "Passez par https://."),
        },
        Some(a) => a.ip(),
        None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
    };
    if !public() && !crate::direct::local_address(ip) {
        return error(request, 403, "Page web réservée au réseau local.");
    }
    let url = request.url().to_owned();
    let path = url.split('?').next().unwrap_or("/").to_owned();
    let method = request.method().clone();
    if path.starts_with("/web/") {
        return web_route(request, &method, &path, ip);
    }
    if path.starts_with("/v1/") {
        if session_of(&request).is_none() {
            return error(request, 401, "Session expirée : reconnectez-vous.");
        }
        if DENIED.iter().any(|d| path.starts_with(d)) {
            return error(request, 403, "Pas disponible sur la page web du serveur.");
        }
        let mut body = Vec::new();
        let _ = request.as_reader().take(MAX_BODY).read_to_end(&mut body);
        let timeout = Duration::from_secs(if path.contains("/recherche") { 120 } else { 30 });
        return match local_api::request_with_timeout(
            method.as_str(),
            &url,
            (!body.is_empty()).then_some(body.as_slice()),
            timeout,
        ) {
            Ok((kind, raw)) => {
                let kind = if kind.is_empty() {
                    "application/json".to_owned()
                } else {
                    kind
                };
                send(request, 200, &kind, raw, Vec::new());
            }
            Err(local_api::ClientError::Refused(m)) => error(request, 400, &m),
            Err(local_api::ClientError::Busy) => {
                error(request, 503, "Le catalogue est très occupé…")
            }
            Err(_) => error(request, 503, "Le service Veldra redémarre…"),
        };
    }
    static_file(request, &path);
}

fn web_route(mut request: Request, method: &Method, path: &str, ip: IpAddr) {
    match (method, path) {
        (Method::Get, "/web/etat") => {
            let connected = session_of(&request).is_some();
            let acc = account();
            send_json(
                request,
                200,
                &json!({
                    "compte": acc.as_ref().map(WebAccount::public),
                    "connecte": connected,
                    "nom": server_name(),
                    "acces": running().get().map(|a| a.name()),
                }),
                Vec::new(),
            );
        }
        (Method::Get, "/web/defi") => {
            let Some(acc) = account() else {
                return error(
                    request,
                    409,
                    "Aucun compte reçu de l'application : ouvrez Veldra Mesh sur votre PC et connectez-vous une fois.",
                );
            };
            send_json(
                request,
                200,
                &json!({ "salt": acc.salt, "iterations": acc.iterations, "challenge": new_challenge() }),
                Vec::new(),
            );
        }
        (Method::Post, "/web/connexion") => {
            if locked_out(ip) {
                return error(request, 429, "Trop d'essais : réessayez dans 10 minutes.");
            }
            let mut body = Vec::new();
            let _ = request.as_reader().take(4096).read_to_end(&mut body);
            let value: Value = serde_json::from_slice(&body).unwrap_or_default();
            let challenge = value["challenge"].as_str().unwrap_or_default();
            let proof = value["proof"].as_str().unwrap_or_default();
            let pseudo = value["pseudo"].as_str().unwrap_or_default();
            let Some(acc) = account() else {
                return error(request, 409, "Aucun compte reçu de l'application.");
            };
            let same_pseudo = pseudo.to_lowercase() == acc.pseudo.to_lowercase();
            if !take_challenge(challenge) || !same_pseudo || !acc.check(challenge, proof) {
                record_fail(ip);
                return error(request, 401, "Pseudo ou mot de passe incorrect.");
            }
            fails()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&ip);
            let long = value["remember"].as_bool() == Some(true);
            let life = match (public(), long) {
                (true, true) => SESSION_PUBLIC_LONG,
                (true, false) => SESSION_PUBLIC,
                (false, true) => SESSION_LONG,
                (false, false) => SESSION,
            };
            let id = random_hex();
            sessions()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id.clone(), Instant::now() + life);
            let cookie = format!(
                "{COOKIE}={id}; Path=/; HttpOnly; SameSite=Strict{}{}",
                if public() { "; Secure" } else { "" },
                if long {
                    format!("; Max-Age={}", life.as_secs())
                } else {
                    String::new()
                }
            );
            send_json(
                request,
                200,
                &json!({ "pseudo": acc.pseudo, "fingerprint": acc.fingerprint }),
                vec![header("Set-Cookie", &cookie)],
            );
        }
        (Method::Post, "/web/deconnexion") => {
            if let Some(id) = session_of(&request) {
                sessions()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&id);
            }
            let cookie = format!("{COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0");
            send_json(
                request,
                200,
                &json!({ "done": true }),
                vec![header("Set-Cookie", &cookie)],
            );
        }
        _ => error(request, 404, "Route inconnue."),
    }
}

/// Name of the server shown on the page (variable `VELDRA_NOM`, otherwise name of
/// the machine).
fn server_name() -> String {
    std::env::var("VELDRA_NOM")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|n| n.trim().chars().take(40).collect::<String>())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Veldra Mesh".into())
}

fn content_type(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js" | "mjs") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("woff2") => "font/woff2",
        Some("json") => "application/json",
        Some("ico") => "image/x-icon",
        _ => "application/octet-stream",
    }
}

fn static_file(request: Request, path: &str) {
    let rel = path.trim_start_matches('/');
    let rel = if rel.is_empty() { "index.html" } else { rel };
    let Some(data) = interface::file(rel) else {
        return error(request, 404, "Fichier introuvable.");
    };
    if rel == "index.html" {
        // Marks the page: the interface then goes through this server.
        let html = String::from_utf8_lossy(data).replacen("<html", "<html data-web=\"1\"", 1);
        return send(
            request,
            200,
            content_type(rel),
            html.into_bytes(),
            Vec::new(),
        );
    }
    send(request, 200, content_type(rel), data.to_vec(), Vec::new());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_only_once() {
        let c = new_challenge();
        assert!(take_challenge(&c));
        assert!(!take_challenge(&c));
        assert!(!take_challenge("inconnu"));
    }

    #[test]
    fn lockout_after_five_failures() {
        let ip: IpAddr = "192.168.1.77".parse().unwrap();
        for _ in 0..MAX_FAILS {
            assert!(!locked_out(ip));
            record_fail(ip);
        }
        assert!(locked_out(ip));
    }

    #[test]
    fn embedded_interface() {
        assert!(interface::file("index.html").is_some_and(|f| f.starts_with(b"<!")));
        assert!(interface::file("js/app.js").is_some());
        assert!(!interface::FILES
            .iter()
            .any(|(n, _, _)| n.starts_with("vendor/")));
    }

    /// Every stylesheet keeps its blocks: a lost brace silently drops or
    /// applies a whole `@media`/`@keyframes` block (the right panel vanished
    /// in 0.3.x after the comment translation stripped them).
    #[test]
    fn stylesheets_keep_their_blocks() {
        let mut checked = 0;
        for (name, _, _) in interface::FILES
            .iter()
            .filter(|(n, _, _)| n.ends_with(".css"))
        {
            let css = String::from_utf8_lossy(interface::file(name).unwrap()).into_owned();
            let mut code = String::new();
            let mut rest = css.as_str();
            while let Some(start) = rest.find("/*") {
                code.push_str(&rest[..start]);
                rest = rest[start + 2..].split_once("*/").map_or("", |(_, r)| r);
            }
            code.push_str(rest);
            let mut depth = 0i32;
            for c in code.chars() {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                assert!(depth >= 0, "{name}: unexpected '}}'");
            }
            assert_eq!(depth, 0, "{name}: unclosed '{{'");
            for at in ["@media", "@keyframes", "@supports"] {
                for (i, _) in code.match_indices(at) {
                    // The block of an at-rule holds rules or keyframes,
                    // never bare declarations.
                    let prelude = &code[i..];
                    let brace = prelude.find('{').unwrap_or(prelude.len());
                    let mut depth = 0;
                    let mut nested = false;
                    for c in prelude[brace..].chars() {
                        match c {
                            '{' => {
                                depth += 1;
                                nested |= depth > 1;
                            }
                            '}' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    assert!(
                        nested,
                        "{name}: {at} without its block: {}",
                        prelude.lines().next().unwrap_or("")
                    );
                }
            }
            checked += 1;
        }
        assert!(checked > 10, "stylesheets not embedded");
    }

    #[test]
    fn file_types() {
        assert_eq!(content_type("js/app.js"), "text/javascript; charset=utf-8");
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
    }
}
