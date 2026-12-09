//! Plugins de la Boutique côté application : relais vers le service, et
//! schéma d'adresse `plugin://localhost/<id>/<chemin>`
//! (`http://plugin.localhost/<id>/<chemin>` sous Windows) qui sert à
//! l'iframe d'un plugin les fichiers de son archive.
//!
//! Isolation (voir docs/PLUGINS.md) : l'interface ouvre le plugin dans une
//! iframe `sandbox="allow-scripts"` (origine opaque : ni stockage, ni
//! cookies, ni accès à la page de Veldra). Chaque page HTML reçoit en plus
//! une CSP stricte : scripts, styles et images de ce schéma seulement,
//! aucune connexion (sauf `https:` avec la permission `internet`), aucun
//! formulaire, aucun cadre. Les commandes Tauri ne sont permises qu'à la
//! fenêtre principale (capabilities/default.json), jamais à ce schéma.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tauri::http::{Request, Response, StatusCode};
use tauri_plugin_dialog::DialogExt;
use veldra_core::local_api;
use veldra_core::shop::is_hex;
use veldra_core::shop::plugin::FILE_TYPES;
use veldra_core::shop::zip::path_ok;

use crate::commands::{blocking, CommandResult};
use crate::proxy::{service, service_timeout};

const FILE_TIMEOUT: Duration = Duration::from_secs(30);
const LOAD_TIMEOUT: Duration = Duration::from_secs(60);
/// Liste des plugins gardée un moment pour bâtir la CSP de leurs pages.
const LIST_FOR: Duration = Duration::from_secs(5);
/// Guide « Comment créer mon plugin » : texte seulement.
const MAX_TEXT: usize = 512 * 1024;

#[tauri::command]
pub async fn plugins_list() -> CommandResult<Value> {
    service("GET", "/v1/boutique/plugins".into(), None).await
}

/// Charge une archive à l'essai, sans la publier.
#[tauri::command]
pub async fn plugin_test_load(package_b64: String) -> CommandResult<Value> {
    let body = json!({ "package_b64": package_b64 });
    let path = "/v1/boutique/plugins/essai".to_owned();
    service_timeout("POST", path, Some(body), LOAD_TIMEOUT).await
}

#[tauri::command]
pub async fn plugin_test_remove() -> CommandResult<Value> {
    service("DELETE", "/v1/boutique/plugins/essai".into(), None).await
}

/// Enregistre un texte (le guide des plugins) là où l'utilisateur le
/// choisit. Renvoie `false` s'il a annulé.
#[tauri::command]
pub async fn save_text_file(
    app: tauri::AppHandle,
    name: String,
    text: String,
) -> CommandResult<bool> {
    if text.len() > MAX_TEXT {
        return Err("Texte trop long.".into());
    }
    let name: String = name
        .chars()
        .filter(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        .take(80)
        .collect();
    let name = if name.ends_with(".txt") {
        name
    } else {
        format!("{name}.txt")
    };
    blocking(move || {
        let Some(path) = app
            .dialog()
            .file()
            .set_file_name(&name)
            .add_filter("Texte", &["txt"])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(false);
        };
        std::fs::write(&path, text).map_err(|e| format!("Enregistrement impossible : {e}"))?;
        Ok(true)
    })
    .await
}

static LIST: Mutex<Option<(Instant, Value)>> = Mutex::new(None);

/// Permissions d'un plugin installé (liste relue toutes les 5 s au plus).
fn permissions(id: &str) -> Option<Vec<String>> {
    let cached = LIST.lock().ok().and_then(|c| {
        c.as_ref()
            .filter(|(at, _)| at.elapsed() < LIST_FOR)
            .map(|(_, v)| v.clone())
    });
    let list = match cached {
        Some(v) => v,
        None => {
            let (_, raw) =
                local_api::request_with_timeout("GET", "/v1/boutique/plugins", None, FILE_TIMEOUT)
                    .ok()?;
            let v: Value = serde_json::from_slice(&raw).ok()?;
            if let Ok(mut c) = LIST.lock() {
                *c = Some((Instant::now(), v.clone()));
            }
            v
        }
    };
    let plugin = list.as_array()?.iter().find(|p| p["id"] == id)?;
    Some(
        plugin["permissions"]
            .as_array()?
            .iter()
            .filter_map(|p| p.as_str().map(str::to_owned))
            .collect(),
    )
}

/// CSP d'une page de plugin.
pub fn page_csp(internet: bool) -> String {
    let own = "plugin: http://plugin.localhost";
    let net = if internet { " https:" } else { "" };
    format!(
        "default-src 'none'; script-src {own}; style-src {own} 'unsafe-inline'; \
         img-src {own} data: blob:{net}; media-src {own} data: blob:{net}; font-src {own}{net}; \
         connect-src {}; frame-src 'none'; worker-src 'none'; object-src 'none'; \
         form-action 'none'; base-uri 'none'",
        if internet { "https:" } else { "'none'" }
    )
}

/// `/<id>/<chemin>` → identifiant et chemin dans l'archive.
fn split(path: &str) -> Option<(&str, &str)> {
    let (id, file) = path.trim_start_matches('/').split_once('/')?;
    (is_hex(id, 32) && path_ok(file)).then_some((id, file))
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = code;
    r
}

/// Répond à une demande du schéma `plugin`.
pub fn respond(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some((id, file)) = split(request.uri().path()) else {
        return status(StatusCode::NOT_FOUND);
    };
    let url = format!("/v1/boutique/{id}/plugin/{file}");
    let Ok((mime, bytes)) = local_api::request_with_timeout("GET", &url, None, FILE_TIMEOUT) else {
        return status(StatusCode::NOT_FOUND);
    };
    let base = |m: &str| m.split(';').next().unwrap_or_default().trim().to_owned();
    if !FILE_TYPES.iter().any(|(_, m)| base(m) == base(&mime)) {
        return status(StatusCode::NOT_FOUND);
    }
    let mut builder = Response::builder()
        .status(StatusCode::OK)
        .header("Content-Type", mime.as_str())
        .header("X-Content-Type-Options", "nosniff")
        .header("Cache-Control", "no-store")
        // Modules JS : l'iframe a une origine opaque.
        .header("Access-Control-Allow-Origin", "*");
    if mime.starts_with("text/html") || mime == "image/svg+xml" {
        let Some(perms) = permissions(id) else {
            return status(StatusCode::NOT_FOUND);
        };
        let csp = if mime == "image/svg+xml" {
            "default-src 'none'; style-src 'unsafe-inline'".to_owned()
        } else {
            page_csp(perms.iter().any(|p| p == "internet"))
        };
        builder = builder.header("Content-Security-Policy", csp);
    }
    builder
        .body(bytes)
        .unwrap_or_else(|_| status(StatusCode::INTERNAL_SERVER_ERROR))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_paths() {
        let id = "0123456789abcdef0123456789abcdef";
        assert_eq!(split(&format!("/{id}/js/app.js")), Some((id, "js/app.js")));
        assert!(split(&format!("/{id}/../x")).is_none());
        assert!(split(&format!("/{id}/")).is_none());
        assert!(split("/abc/index.html").is_none());
    }

    #[test]
    fn strict_csp() {
        let closed = page_csp(false);
        assert!(closed.contains("connect-src 'none'"));
        assert!(!closed.contains("https:"));
        assert!(!closed.contains("ipc"));
        assert!(page_csp(true).contains("connect-src https:"));
    }
}
