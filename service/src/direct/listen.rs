//! Container side of the direct connection: listening, signature
//! verification and relay routes (see the parent module).

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tiny_http::{Header, Method, Request, Response, Server};
use veldra_core::settings::Settings;
use veldra_core::{fsutil, paths};

use super::{H_DATE, H_NONCE, H_SIGNATURE, MAX_SKEW, PREFIX};
use crate::relay::RelayConfig;

/// Token file, in the data folder.
const TOKEN_FILE: &str = "jeton-direct";
/// Maximum size of a request.
const MAX_BODY: u64 = 256 * 1024;
/// Log lines returned to the application.
const LOG_LINES: usize = 300;
/// Maximum number of nonces kept (beyond that, the oldest are forgotten).
const MAX_NONCES: usize = 10_000;

/// Listening port, if the direct connection is requested:
/// `VELDRA_CONNEXION_DIRECTE=1` (port 47820) or a port number.
pub fn port() -> Option<u16> {
    let raw = std::env::var("VELDRA_CONNEXION_DIRECTE").ok()?;
    match raw.trim() {
        "" | "0" | "non" | "no" | "false" => None,
        "1" | "oui" | "yes" | "true" => Some(super::DEFAULT_PORT),
        p => p.parse().ok().filter(|p| *p >= 1024),
    }
}

/// Token given by `VELDRA_JETON`, or already created in the data folder.
fn existing_token() -> std::io::Result<Option<String>> {
    if let Ok(t) = std::env::var("VELDRA_JETON") {
        let t = t.trim().to_owned();
        if !super::valid_token(&t) {
            return Err(std::io::Error::other(format!(
                "VELDRA_JETON doit faire au moins {} caractères, sans espace",
                super::MIN_TOKEN_LEN
            )));
        }
        return Ok(Some(t));
    }
    let file = paths::data_dir().join(TOKEN_FILE);
    Ok(std::fs::read_to_string(file)
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| super::valid_token(t)))
}

/// Container token: `VELDRA_JETON` if given, otherwise the one created at
/// first launch in the data folder (readable by this account only).
/// True as the second value when it has just been created.
fn token() -> std::io::Result<(String, bool)> {
    if let Some(t) = existing_token()? {
        return Ok((t, false));
    }
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let t = hex::encode(bytes);
    fsutil::write_private(&paths::data_dir().join(TOKEN_FILE), t.as_bytes())?;
    Ok((t, true))
}

/// `veldrad jeton`: prints the token to paste into the application. Never creates
/// it: the service does that, under its own account.
pub fn print_token() -> std::io::Result<()> {
    match existing_token()? {
        Some(t) => {
            println!("{t}");
            Ok(())
        }
        None => Err(std::io::Error::other(
            "pas encore de jeton : il est créé au premier démarrage du service",
        )),
    }
}

/// Folder of the container's shares (`VELDRA_PARTAGES`), if it exists.
pub fn share_root() -> Option<PathBuf> {
    let root = PathBuf::from(std::env::var_os("VELDRA_PARTAGES")?);
    (root.is_absolute() && root.is_dir()).then_some(root)
}

/// Subfolders of the shares folder, sorted by name.
pub fn share_folders(root: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut list: Vec<PathBuf> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter(|e| !e.file_name().to_string_lossy().starts_with('.'))
        .map(|e| e.path())
        .collect();
    list.sort();
    list.truncate(200);
    list
}

/// True if `path` is a direct subfolder of `root`, with no link that
/// leads out of it.
pub fn inside(root: &Path, path: &Path) -> bool {
    if path.parent() != Some(root) {
        return false;
    }
    match (root.canonicalize(), path.canonicalize()) {
        (Ok(r), Ok(p)) => p.parent() == Some(r.as_path()) && p.is_dir(),
        _ => false,
    }
}

/// Starts listening, if requested. Without a valid token, nothing listens.
pub fn start() {
    let Some(port) = port() else {
        return;
    };
    let token = match token() {
        Ok((t, created)) => {
            if created {
                eprintln!("direct connection: new token created (to paste in Settings › Server): {t}");
            } else {
                eprintln!("direct connection: token shown by `veldrad jeton`");
            }
            t
        }
        Err(e) => {
            eprintln!("direct connection disabled: {e}");
            return;
        }
    };
    // IPv6 and IPv4 together if possible, otherwise IPv4 only.
    let server = Server::http(SocketAddr::from((Ipv6Addr::UNSPECIFIED, port)))
        .or_else(|_| Server::http(SocketAddr::from((Ipv4Addr::UNSPECIFIED, port))));
    let server = match server {
        Ok(s) => Arc::new(s),
        Err(e) => {
            eprintln!("direct connection: port {port} unavailable: {e}");
            return;
        }
    };
    eprintln!("direct connection: listening on port {port} (local network only)");
    let guard = Arc::new(Guard::new(token));
    for _ in 0..2 {
        let (server, guard) = (server.clone(), guard.clone());
        let _ = std::thread::Builder::new()
            .name("direct".into())
            .spawn(move || {
                while let Ok(request) = server.recv() {
                    handle(request, &guard);
                }
            });
    }
}

struct Guard {
    token: String,
    seen: Mutex<HashMap<String, u64>>,
}

impl Guard {
    fn new(token: String) -> Self {
        Self {
            token,
            seen: Mutex::new(HashMap::new()),
        }
    }

    /// Verifies the signature; returns the nonce of the request.
    fn check(&self, request: &Request, body: &[u8], now: u64) -> Result<String, &'static str> {
        let get = |name: &'static str| {
            request
                .headers()
                .iter()
                .find(|h| h.field.equiv(name))
                .map(|h| h.value.as_str().trim().to_owned())
        };
        let (Some(date), Some(nonce), Some(signature)) =
            (get(H_DATE), get(H_NONCE), get(H_SIGNATURE))
        else {
            return Err("Demande non signée.");
        };
        let date: u64 = date.parse().map_err(|_| "Date invalide.")?;
        if date.abs_diff(now) > MAX_SKEW {
            return Err("Horloge du PC et du conteneur trop différentes.");
        }
        if !super::valid_nonce(&nonce) {
            return Err("Demande invalide.");
        }
        let expected = super::sign_request(
            &self.token,
            request.method().as_str(),
            request.url(),
            date,
            &nonce,
            body,
        );
        if !super::same(&expected, &signature.to_ascii_lowercase()) {
            return Err("Jeton invalide.");
        }
        let mut seen = self.seen.lock().map_err(|_| "occupé")?;
        seen.retain(|_, t| t.abs_diff(now) <= 2 * MAX_SKEW);
        if seen.len() >= MAX_NONCES {
            return Err("Trop de demandes.");
        }
        if seen.insert(nonce.clone(), date).is_some() {
            return Err("Demande déjà reçue.");
        }
        Ok(nonce)
    }
}

fn handle(mut request: Request, guard: &Guard) {
    // Never answer to the Internet: we cut off without saying anything.
    let local = request
        .remote_addr()
        .is_some_and(|a| super::local_address(a.ip()));
    if !local {
        let _ = request.respond(Response::empty(403));
        return;
    }
    let mut body = Vec::new();
    if request
        .as_reader()
        .take(MAX_BODY + 1)
        .read_to_end(&mut body)
        .is_err()
        || body.len() as u64 > MAX_BODY
    {
        respond(
            request,
            guard,
            None,
            400,
            json!({ "error": "Demande trop lourde." }),
        );
        return;
    }
    let nonce = match guard.check(&request, &body, super::now()) {
        Ok(n) => n,
        Err(e) => {
            respond(request, guard, None, 401, json!({ "error": e }));
            return;
        }
    };
    let (code, value, restart) = match route(request.method(), request.url(), &body) {
        Ok((value, restart)) => (200, value, restart),
        Err((code, message)) => (code, json!({ "error": message }), false),
    };
    respond(request, guard, Some(&nonce), code, value);
    if restart {
        crate::update::restart_in_place();
    }
}

fn respond(request: Request, guard: &Guard, nonce: Option<&str>, code: u16, value: Value) {
    let body = value.to_string().into_bytes();
    let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("valid header");
    let mut response = Response::from_data(body.clone())
        .with_status_code(code)
        .with_header(header("Content-Type", "application/json"));
    if let Some(nonce) = nonce {
        let signature = super::sign_response(&guard.token, nonce, code, &body);
        response = response.with_header(header(H_SIGNATURE, &signature));
    }
    let _ = request.respond(response);
}

type Routed = Result<(Value, bool), (u16, String)>;

fn route(method: &Method, url: &str, body: &[u8]) -> Routed {
    let path = url
        .strip_prefix(PREFIX)
        .ok_or((404, "Route inconnue.".to_owned()))?;
    match (method, path) {
        (Method::Get, "/etat") => Ok((crate::relay::state_value("docker", "active"), false)),
        (Method::Put, "/config") => {
            let config: RelayConfig = serde_json::from_slice(body)
                .map_err(|_| (400, "Réglages invalides.".to_owned()))?;
            let settings = config.apply_to(Settings::load());
            settings
                .save()
                .map_err(|e| (500, format!("Réglages non enregistrés : {e}")))?;
            eprintln!("direct connection: settings received, restarting");
            Ok((json!({ "saved": true }), true))
        }
        (Method::Get, "/cle") => {
            let token = existing_token()
                .ok()
                .flatten()
                .ok_or((500, "Jeton du conteneur introuvable.".to_owned()))?;
            veldra_core::server_key::seal_for_transport(&crate::relay::export_keys(), &token)
                .map(|v| (v, false))
                .map_err(|e| (500, e.to_string()))
        }
        (Method::Put, "/cle") => {
            let token = existing_token()
                .ok()
                .flatten()
                .ok_or((500, "Jeton du conteneur introuvable.".to_owned()))?;
            let value: Value =
                serde_json::from_slice(body).map_err(|_| (400, "Demande invalide.".to_owned()))?;
            let keys = veldra_core::server_key::open_from_transport(&value, &token)
                .map_err(|e| (400, e.to_string()))?;
            crate::relay::import_keys(keys).map_err(|e| (500, e.to_string()))?;
            Ok((json!({ "done": true }), true))
        }
        (Method::Put, "/compte") => {
            let token = existing_token()
                .ok()
                .flatten()
                .ok_or((500, "Jeton du conteneur introuvable.".to_owned()))?;
            let value: Value =
                serde_json::from_slice(body).map_err(|_| (400, "Demande invalide.".to_owned()))?;
            let raw = veldra_core::server_key::open_bytes_from_transport(&value, &token)
                .map_err(|e| (400, e.to_string()))?;
            let account: veldra_core::web_account::WebAccount =
                serde_json::from_slice(&raw).map_err(|_| (400, "Compte illisible.".to_owned()))?;
            crate::web_page::set_account(&account).map_err(|e| (400, e))?;
            Ok((json!({ "done": true }), false))
        }
        (Method::Put, "/pageweb") => {
            let page: veldra_core::relay_settings::PageWeb =
                serde_json::from_slice(body).map_err(|_| (400, "Réglage invalide.".to_owned()))?;
            // No SSH to a container: the page serves on the local network.
            let page = veldra_core::relay_settings::PageWeb {
                access: "reseau".into(),
                ..page
            };
            crate::web_page::configure(page)
                .map_err(|e| (500, format!("Réglage non enregistré : {e}")))?;
            eprintln!("direct connection: web page set, restarting");
            Ok((json!({ "saved": true }), true))
        }
        (Method::Get, "/journal") => Ok((json!({ "text": app_log() }), false)),
        (Method::Post, "/torznab") => {
            #[derive(serde::Deserialize)]
            struct Ask {
                action: String,
            }
            let ask: Ask =
                serde_json::from_slice(body).map_err(|_| (400, "Demande invalide.".to_owned()))?;
            crate::relay::torznab_value(&ask.action)
                .map(|v| (v, false))
                .map_err(|e| (502, e))
        }
        (Method::Post, "/action") => {
            #[derive(serde::Deserialize)]
            struct Action {
                action: String,
            }
            let ask: Action =
                serde_json::from_slice(body).map_err(|_| (400, "Demande invalide.".to_owned()))?;
            match ask.action.as_str() {
                "redemarrer" => {
                    eprintln!("direct connection: restart requested");
                    Ok((json!({ "done": true }), true))
                }
                "seance" if crate::disk_sleep::run_now() => Ok((json!({ "done": true }), false)),
                "seance" => Err((409, "La veille des disques n'est pas activée.".into())),
                "maj-verifier" | "maj-installer" | "maj-precedente" => {
                    crate::relay::update_call(&ask.action[4..])
                        .map(|v| (v, false))
                        .map_err(|e| (409, e))
                }
                _ => Err((
                    400,
                    "Un conteneur se démarre et s'arrête depuis le NAS (Docker).".into(),
                )),
            }
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

/// End of the log kept by the container launcher (`VELDRA_JOURNAL`).
fn app_log() -> String {
    let Some(path) = std::env::var_os("VELDRA_JOURNAL").map(PathBuf::from) else {
        return "Journal : « docker logs » sur le NAS.".into();
    };
    let Ok(mut file) = std::fs::File::open(path) else {
        return String::new();
    };
    let len = file.metadata().map_or(0, |m| m.len());
    let _ = file.seek(SeekFrom::Start(len.saturating_sub(256 * 1024)));
    let mut raw = Vec::new();
    let _ = file.read_to_end(&mut raw);
    let text = String::from_utf8_lossy(&raw);
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_direct_subfolders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("partages");
        std::fs::create_dir_all(root.join("Films")).unwrap();
        std::fs::create_dir_all(root.join("Films/Vacances")).unwrap();
        std::fs::create_dir_all(dir.path().join("ailleurs")).unwrap();
        assert!(inside(&root, &root.join("Films")));
        assert!(!inside(&root, &root.join("Films/Vacances")));
        assert!(!inside(&root, &root.join("../ailleurs")));
        assert!(!inside(&root, &root.join("absent")));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.path().join("ailleurs"), root.join("lien")).unwrap();
            assert!(!inside(&root, &root.join("lien")));
        }
        assert_eq!(
            share_folders(&root),
            vec![root.join("Films")],
            "pas de lien"
        );
    }

    #[test]
    fn routes_refuse_unknown() {
        assert!(route(&Method::Get, "/v1/autre", b"").is_err());
        assert!(route(
            &Method::Post,
            "/v1/direct/action",
            br#"{"action":"arreter"}"#
        )
        .is_err());
        let (v, restart) = route(
            &Method::Post,
            "/v1/direct/action",
            br#"{"action":"redemarrer"}"#,
        )
        .unwrap();
        assert!(restart && v["done"] == true);
    }
}
