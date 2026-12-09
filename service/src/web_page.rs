//! Page web d'un serveur Docker ou NAS (port 47821, réseau local seulement).
//!
//! C'est la même interface que l'application (fichiers de app/ui rangés dans
//! le service à la compilation), branchée sur le service de ce serveur. On
//! s'y connecte avec le compte de l'application : pseudo et mot de passe
//! repris tout seuls (voir `veldra_core::compte_web`), qu'on ne change que
//! dans l'application. Le mot de passe ne passe jamais sur le réseau : le
//! navigateur prouve qu'il le connaît en répondant à un défi.
//!
//! Allumée ou éteinte depuis l'application (Réglages › Serveur), avec trois
//! accès (voir `relais_reglages::PageWeb`) :
//!
//! - « public » : HTTPS sur toutes les adresses (certificat propre au
//!   serveur, créé une fois, empreinte affichée dans l'application). Le
//!   chiffrement est fait par un petit relais TLS (`tls`) devant le serveur
//!   HTTP interne, qui n'écoute que sur 127.0.0.1. Sessions plus courtes,
//!   cookie `Secure`, essais limités par adresse et au total.
//! - « reseau » : HTTP, réseau local et Tailscale seulement (192.168…, 10…,
//!   172.16-31…, 100.64…) ; toute autre adresse est refusée.
//! - « tunnel » : HTTP sur 127.0.0.1 seulement ; l'application l'ouvre par
//!   un tunnel SSH (lien `http://localhost:…` sur le PC).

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

    /// Contenu d'un fichier de l'interface (`js/app.js`…).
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
/// Session : 12 heures, ou 30 jours avec « Rester connecté ». Page
/// publique : 2 heures, ou 7 jours.
const SESSION: Duration = Duration::from_secs(12 * 3600);
const SESSION_LONG: Duration = Duration::from_secs(30 * 24 * 3600);
const SESSION_PUBLIC: Duration = Duration::from_secs(2 * 3600);
const SESSION_PUBLIC_LONG: Duration = Duration::from_secs(7 * 24 * 3600);
/// Page publique : au-delà de tant d'échecs en tout (toutes adresses) en
/// 10 minutes, plus aucun essai n'est accepté avant la fin de la pause.
const MAX_FAILS_ALL: u32 = 30;
const CHALLENGE_LIFE: Duration = Duration::from_secs(120);
/// Échecs permis par adresse avant une pause de 10 minutes.
const MAX_FAILS: u32 = 5;
const LOCKOUT: Duration = Duration::from_secs(600);
const MAX_BODY: u64 = 8 * 1024 * 1024;
/// Routes du service que la page web n'ouvre jamais : fichiers du PC qui
/// sert la page (tunnels VPN), clé de créateur, contre-signature.
const DENIED: &[&str] = &[
    "/v1/vpn/wireguard",
    "/v1/maj/createur",
    "/v1/maj/contresigner",
];

/// Port donné par `VELDRA_PAGE_WEB` (numéro, ou 1 pour 47821, 0 pour la
/// couper), réglage de départ d'un conteneur Docker.
fn env_port() -> Option<u16> {
    let raw = std::env::var("VELDRA_PAGE_WEB").ok()?;
    match raw.trim() {
        "" | "0" | "non" | "no" | "false" => None,
        "1" | "oui" | "yes" | "true" => Some(DEFAULT_PORT),
        p => p.parse().ok().filter(|p| *p >= 1024),
    }
}

/// Accès à la page web.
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

/// Port de la page web, si elle est allumée. Le réglage choisi dans
/// l'application l'emporte sur l'environnement. Seulement sur un relais.
pub fn port() -> Option<u16> {
    mode().map(|(port, _)| port)
}

/// Accès choisi (rien si la page est éteinte).
pub fn access() -> Option<&'static str> {
    mode().map(|(_, a)| a.name())
}

/// Port et accès, d'après le réglage de l'application, sinon d'après
/// l'environnement (conteneur Docker : réseau local, comme avant).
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

/// Accès de la page en marche (fixé au démarrage du service).
fn running() -> &'static OnceLock<Access> {
    static A: OnceLock<Access> = OnceLock::new();
    &A
}

fn public() -> bool {
    running().get() == Some(&Access::Public)
}

/// Réglage demandé par l'application ; renvoie le port et l'accès qui en
/// découlent (le service redémarre ensuite pour les prendre).
pub fn configure(
    page: veldra_core::relay_settings::PageWeb,
) -> std::io::Result<Option<(u16, Access)>> {
    let mut settings = veldra_core::settings::Settings::load();
    settings.page_web = Some(page.sanitized());
    settings.save()?;
    Ok(mode())
}

/// Empreinte SHA-256 du certificat HTTPS (accès public), pour que
/// l'utilisateur reconnaisse son serveur dans l'avertissement du navigateur.
pub fn certificate_fingerprint() -> Option<String> {
    tls::fingerprint()
}

// --- Compte ------------------------------------------------------------------

fn account_path() -> std::path::PathBuf {
    paths::data_dir().join(ACCOUNT_FILE)
}

pub fn account() -> Option<WebAccount> {
    let raw = std::fs::read(account_path()).ok()?;
    serde_json::from_slice::<WebAccount>(&raw)
        .ok()
        .filter(WebAccount::valid)
}

/// Compte envoyé par l'application. Un autre mot de passe ou un autre
/// pseudo ferme les sessions ouvertes.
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

// --- Sessions, défis, échecs -----------------------------------------------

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

/// Un défi ne sert qu'une fois.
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

// --- Serveur -----------------------------------------------------------------

/// Lance la page web, si elle est demandée (relais seulement).
pub fn start() {
    let Some((port, access)) = mode() else { return };
    let _ = running().set(access);
    // Accès public : le serveur HTTP n'écoute que sur 127.0.0.1 (port
    // choisi par le système), derrière le relais TLS.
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
            eprintln!("page web : port {port} indisponible : {e}");
            return;
        }
    };
    if access == Access::Public {
        let Some(inner) = server.server_addr().to_ip() else {
            return;
        };
        if let Err(e) = tls::start(port, inner) {
            eprintln!("page web : HTTPS impossible sur le port {port} : {e}");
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
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("en-tête valide")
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
        // Accès public : la connexion vient du relais TLS, qui a noté
        // l'adresse réelle du navigateur.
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

/// Nom du serveur affiché sur la page (variable `VELDRA_NOM`, sinon nom de
/// la machine).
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
        // Marque la page : l'interface passe alors par ce serveur.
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

    #[test]
    fn file_types() {
        assert_eq!(content_type("js/app.js"), "text/javascript; charset=utf-8");
        assert_eq!(content_type("index.html"), "text/html; charset=utf-8");
    }
}
