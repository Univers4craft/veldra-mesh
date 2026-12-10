//! Routes of the local calendar API.
//!
//! - `GET /v1/calendrier?mois=AAAA-MM&sources=tmdb,tvmaze&pays=FR&langue=fr-FR`
//! - `POST /v1/calendrier/evenements`: adds (or edits, with `id`) an event.
//! - `DELETE /v1/calendrier/evenements/<id>`

use std::sync::Arc;

use tiny_http::{Method, Request};

use super::{Calendar, Event, Month, SOURCES};
use crate::api::{body, Reply};

pub fn route(
    calendar: &Arc<Calendar>,
    rt: &tokio::runtime::Handle,
    request: &mut Request,
    path: &[&str],
    query: &str,
) -> Reply {
    let method = request.method().clone();
    match (method, path) {
        (Method::Get, [""]) => {
            let params: Vec<(String, String)> = url::form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect();
            let param = |name: &str| {
                params
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.as_str())
                    .unwrap_or_default()
            };
            let month = Month::parse(param("mois")).ok_or((400, "Mois invalide.".to_owned()))?;
            let sources: Vec<&'static str> = SOURCES
                .into_iter()
                .filter(|s| param("sources").split(',').any(|w| w == *s))
                .collect();
            let country = clean_code(param("pays"), 2).unwrap_or_else(|| "FR".into());
            let language = clean_code(param("langue"), 5).unwrap_or_else(|| "fr-FR".into());
            let view = calendar.month(rt, month, &sources, &country, &language);
            serde_json::to_value(view).map_err(|e| (500, e.to_string()))
        }
        (Method::Post, ["evenements"]) => {
            let event: Event = body(request)?;
            let saved = calendar.add(event).map_err(|e| (400, e))?;
            serde_json::to_value(saved).map_err(|e| (500, e.to_string()))
        }
        (Method::Delete, ["evenements", id]) => {
            calendar.remove(id).map_err(|e| (500, e))?;
            Ok(serde_json::json!({ "ok": true }))
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

/// Country code ("FR") or language code ("fr-FR"): letters and hyphen only.
fn clean_code(text: &str, len: usize) -> Option<String> {
    (text.len() == len && text.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-'))
        .then(|| text.to_owned())
}
