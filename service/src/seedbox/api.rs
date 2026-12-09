//! Routes `/v1/seedbox` de l'API locale.
//!
//! - `GET /v1/seedbox` : réglage enregistré (sans mot de passe).
//! - `PUT /v1/seedbox` : enregistre `{kind, url, username, password?}` puis teste.
//! - `DELETE /v1/seedbox` : oublie la seedbox et son mot de passe.
//! - `GET /v1/seedbox/etat` : torrents, débits, ratio, place libre.
//! - `POST /v1/seedbox/envoyer` : `{magnet}` ajouté sur la seedbox.
//! - `POST /v1/seedbox/publier` : `{hash, category?, pseudo?}` publié au
//!   catalogue (voir `publish`) ; `category` absent ou « auto » : devinée.
//! - `DELETE /v1/seedbox/publier/<hash>` : retire la fiche de ce torrent.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};
use veldra_core::listing::Category;

use super::{publish, Answer, Ask, Config, Kind};
use crate::api::{body, Reply, Services};

#[derive(Deserialize)]
struct Save {
    kind: Kind,
    url: String,
    #[serde(default)]
    username: String,
    /// Absent ou vide : on garde le mot de passe déjà enregistré.
    #[serde(default)]
    password: Option<String>,
}

#[derive(Deserialize)]
struct Send {
    magnet: String,
}

#[derive(Deserialize)]
struct Publish {
    hash: String,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    pseudo: String,
}

pub fn route(s: &Services, request: &mut Request, path: &[&str]) -> Reply {
    let rt = &s.rt;
    let bad = |e: String| (400, e);
    match (request.method().clone(), path) {
        (Method::Get, [""]) => Ok(config_json()),
        (Method::Put, [""]) => {
            let save: Save = body(request)?;
            let config = Config {
                kind: save.kind,
                url: super::clean_url(&save.url).map_err(bad)?,
                username: save.username.trim().chars().take(200).collect(),
            };
            let password = save.password.filter(|p| !p.is_empty());
            if password.as_ref().is_some_and(|p| p.len() > 1024) {
                return Err((400, "Mot de passe trop long.".into()));
            }
            super::save(&config, password.as_deref()).map_err(bad)?;
            Ok(config_json())
        }
        (Method::Delete, [""]) => {
            super::forget().map_err(bad)?;
            // Sans seedbox, plus personne ne partage ses fiches.
            withdraw_all(s);
            Ok(json!({ "configured": false }))
        }
        (Method::Get, ["etat"]) => match super::run(rt, Ask::Status).map_err(|e| (502, e))? {
            Answer::Status(mut st) => {
                let published = sync_published(s, &st.torrents);
                for t in &mut st.torrents {
                    t.published = published.contains(&t.hash.to_ascii_lowercase());
                }
                serde_json::to_value(st).map_err(|e| (500, e.to_string()))
            }
            _ => Ok(json!({})),
        },
        (Method::Post, ["publier"]) => {
            let ask: Publish = body(request)?;
            let hash = super::check_hash(&ask.hash).map_err(bad)?;
            let category = match ask.category.as_deref().map(str::trim) {
                None | Some("" | "auto") => None,
                Some(c) => Some(Category::parse(c).ok_or((400, "Catégorie inconnue.".into()))?),
            };
            let details = match super::run(rt, Ask::Details(&hash)).map_err(|e| (502, e))? {
                Answer::Details(d) => d,
                _ => return Err((502, "Réponse inattendue de la seedbox.".into())),
            };
            let publisher = s.importer.share_publisher();
            let listing =
                publish::body(&details, category, &ask.pseudo, &publisher).map_err(|e| (422, e))?;
            let title = listing.title.clone();
            let id = s.importer.publish_own(listing).map_err(|e| (500, e))?;
            s.wake_meta.notify_one();
            Ok(json!({ "published": true, "id": id, "title": title }))
        }
        (Method::Delete, ["publier", hash]) => {
            let hash = super::check_hash(hash).map_err(bad)?;
            let key = publish::source_key(&s.importer.share_publisher(), &hash);
            let removed = s
                .catalogue
                .lock()
                .map_err(|_| (500, "Catalogue indisponible.".to_owned()))?
                .remove_source(&key)
                .map_err(|e| (500, e.to_string()))?;
            Ok(json!({ "removed": removed > 0 }))
        }
        (Method::Post, ["envoyer"]) => {
            let send: Send = body(request)?;
            super::check_magnet(send.magnet.trim()).map_err(bad)?;
            super::run(rt, Ask::Add(send.magnet.trim())).map_err(|e| (502, e))?;
            Ok(json!({ "sent": true }))
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

/// Empreintes des torrents publiés depuis la seedbox. Une fiche dont le
/// torrent n'est plus sur la seedbox est retirée : plus personne ne le
/// partage.
fn sync_published(s: &Services, torrents: &[super::Torrent]) -> HashSet<String> {
    let prefix = publish::source_prefix(&s.importer.share_publisher());
    let Ok(cat) = s.catalogue.lock() else {
        return HashSet::new();
    };
    let on_box: HashSet<String> = torrents
        .iter()
        .map(|t| t.hash.to_ascii_lowercase())
        .collect();
    let mut published = HashSet::new();
    for source in cat.sources_with_prefix(&prefix).unwrap_or_default() {
        let hash = source[prefix.len()..].to_owned();
        if on_box.contains(&hash) {
            published.insert(hash);
        } else {
            let _ = cat.remove_source(&source);
        }
    }
    published
}

fn withdraw_all(s: &Services) {
    let prefix = publish::source_prefix(&s.importer.share_publisher());
    if let Ok(cat) = s.catalogue.lock() {
        let _ = cat.remove_sources_with_prefix(&prefix);
    }
}

fn config_json() -> serde_json::Value {
    match super::load() {
        Some(c) => json!({
            "configured": true,
            "kind": c.kind,
            "url": c.url,
            "username": c.username,
            "has_password": super::has_password(),
        }),
        None => json!({ "configured": false }),
    }
}
