//! Routes de l'API locale pour la Boutique (réservées à l'application).

use std::sync::Arc;

use base64::Engine as _;
use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};
use veldra_core::shop::{is_hex, Form};

use super::publish::Publish;
use super::Shop;
use crate::api::{body, body_up_to, Reply};

/// Un fond de 25 Mo en base 64 (34 Mo), sa vignette, ou quatre captures.
const MAX_PUBLISH_BODY: u64 = 40 * 1024 * 1024;

#[derive(Deserialize)]
struct Auto {
    auto: bool,
}

#[derive(Deserialize)]
struct TestPlugin {
    package_b64: String,
}

#[derive(Deserialize)]
struct Hidden {
    hidden: bool,
}

fn not_found() -> (u16, String) {
    (404, "Article introuvable.".into())
}

fn refused(e: impl Into<String>) -> (u16, String) {
    (400, e.into())
}

/// Valeur d'un paramètre de la requête (`forme=…&q=…`).
fn param(query: &str, name: &str) -> Option<String> {
    query
        .split('&')
        .filter_map(|p| p.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| crate::import::text::decode(&v.replace('+', " ")))
}

/// `path` sans « /v1/boutique/ », `query` sans « ? ».
pub fn route(b: &Arc<Shop>, request: &mut Request, path: &[&str], query: &str) -> Reply {
    match (request.method().clone(), path) {
        (Method::Get, [""]) => {
            let form = match param(query, "forme").filter(|f| !f.is_empty()) {
                Some(f) => Some(Form::parse(&f).ok_or_else(|| refused("Forme inconnue."))?),
                None => None,
            };
            let q = param(query, "q").unwrap_or_default();
            Ok(json!(b.list(form, &q)))
        }
        (Method::Get, ["installes"]) => Ok(json!(b.installed())),
        (Method::Get, ["plugins"]) => Ok(json!(b.plugins())),
        (Method::Post, ["plugins", "essai"]) => {
            let t: TestPlugin = body_up_to(request, MAX_PUBLISH_BODY)?;
            let bytes = base64::engine::general_purpose::STANDARD
                .decode(t.package_b64.trim())
                .map_err(|_| refused("Fichier mal transmis."))?;
            Ok(b.load_test(&bytes).map_err(refused)?)
        }
        (Method::Delete, ["plugins", "essai"]) => {
            b.remove_test();
            Ok(json!({}))
        }
        (Method::Post, ["publier"]) => {
            let p: Publish = body_up_to(request, MAX_PUBLISH_BODY)?;
            let item = b.publish(p).map_err(refused)?;
            Ok(json!(item))
        }
        (Method::Post, ["auteur", key, "masquer"]) if is_hex(key, 64) => {
            let h: Hidden = body(request)?;
            b.hide_author(key, h.hidden);
            Ok(json!({}))
        }
        (_, [id, ..]) if !is_hex(id, 32) => Err(not_found()),
        (Method::Get, [id, "apercu"]) => {
            let preview = b.preview(id).ok_or_else(not_found)?;
            Ok(json!({ "preview_hex": preview }))
        }
        (Method::Post, [id, "installer"]) => {
            b.install(id).map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Post, [id, "captures"]) => {
            b.fetch_screenshots(id).map_err(|_| not_found())?;
            Ok(json!({}))
        }
        (Method::Post, [id, "auto"]) => {
            let a: Auto = body(request)?;
            b.set_auto(id, a.auto).map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Delete, [id]) => {
            b.uninstall(id).map_err(refused)?;
            Ok(json!({}))
        }
        (Method::Post, [id, "masquer"]) => {
            let h: Hidden = body(request)?;
            b.hide(id, h.hidden).map_err(|_| not_found())?;
            Ok(json!({}))
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

/// Type et octets d'un fichier.
pub type RawFile = (String, Vec<u8>);

/// Routes qui renvoient des octets bruts plutôt que du JSON :
/// `GET /v1/boutique/<id>/fichier`, `GET /v1/boutique/<id>/capture/<n>` et
/// `GET /v1/boutique/<id>/plugin/<chemin>` (fichier d'un plugin installé).
/// Renvoie `None` si l'adresse n'en est pas une.
pub fn raw(b: &Shop, method: &Method, url: &str) -> Option<Result<RawFile, (u16, String)>> {
    if *method != Method::Get {
        return None;
    }
    let rest = url.strip_prefix("/v1/boutique/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    if let [id, "plugin", ..] = parts.as_slice() {
        let path = parts[2..].join("/");
        let found = is_hex(id, 32).then(|| b.plugin_file(id, &path)).flatten();
        return Some(found.ok_or_else(|| (404, "Fichier introuvable.".into())));
    }
    let found = match parts.as_slice() {
        [id, "fichier"] if is_hex(id, 32) => b.file(id),
        [id, "capture", n] if is_hex(id, 32) => n.parse().ok().and_then(|n| b.capture(id, n)),
        [_, "fichier"] | [_, "capture", _] => None,
        _ => return None,
    };
    Some(found.ok_or_else(|| (404, "Fichier introuvable.".into())))
}
