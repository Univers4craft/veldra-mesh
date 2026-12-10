//! Shop plugins on the application side: relay to the service, and
//! address scheme `plugin://localhost/<id>/<path>`
//! (`http://plugin.localhost/<id>/<path>` on Windows) that serves
//! the files of its archive to a plugin's iframe.
//!
//! Isolation (see docs/PLUGINS.md): the interface opens the plugin in an
//! iframe `sandbox="allow-scripts"` (opaque origin: no storage, no
//! cookies, no access to the Veldra page). Each HTML page also receives
//! a strict CSP: scripts, styles and images from this scheme only,
//! no connection (except `https:` with the `internet` permission), no
//! form, no frame. Tauri commands are allowed only to the
//! main window (capabilities/default.json), never to this scheme.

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
/// Plugin list kept for a while to build the CSP of their pages.
const LIST_FOR: Duration = Duration::from_secs(5);
/// "How to create my plugin" guide: text only.
const MAX_TEXT: usize = 512 * 1024;

#[tauri::command]
pub async fn plugins_list() -> CommandResult<Value> {
    service("GET", "/v1/boutique/plugins".into(), None).await
}

/// Loads an archive for trial, without publishing it.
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

/// Saves a text (the plugins guide) where the user
/// chooses. Returns `false` if they cancelled.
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

/// Permissions of an installed plugin (list re-read every 5 s at most).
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

/// CSP of a plugin page.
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

/// `/<id>/<path>` → identifier and path in the archive.
fn split(path: &str) -> Option<(&str, &str)> {
    let (id, file) = path.trim_start_matches('/').split_once('/')?;
    (is_hex(id, 32) && path_ok(file)).then_some((id, file))
}

fn status(code: StatusCode) -> Response<Vec<u8>> {
    let mut r = Response::new(Vec::new());
    *r.status_mut() = code;
    r
}

/// Answers a request of the `plugin` scheme.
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
        // JS modules: the iframe has an opaque origin.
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
