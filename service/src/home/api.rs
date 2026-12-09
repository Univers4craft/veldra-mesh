//! Routes de l'API locale pour l'accueil et les demandes :
//! `/v1/notifications`, `/v1/suivis`, `/v1/objectifs`, `/v1/doublons` et
//! `/v1/demandes`.

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};

use super::{goals, seasons, tmdb_extra, Home};
use crate::api::{body, Reply};

/// Réponse si l'adresse est une des nôtres, sinon `None`.
pub fn route(home: &Home, request: &mut Request) -> Option<Reply> {
    let method = request.method().clone();
    let url = request.url().to_owned();
    let (path, query) = url.split_once('?').unwrap_or((&url, ""));
    let parts: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    let reply = match (method, parts.as_slice()) {
        (Method::Get, ["v1", "notifications"]) => {
            let items = home.notices.all();
            let unread = items.iter().filter(|n| !n.read).count();
            Ok(json!({ "items": items, "unread": unread }))
        }
        (Method::Post, ["v1", "notifications", "lues"]) => {
            home.notices.mark_all_read();
            Ok(json!({}))
        }
        (Method::Delete, ["v1", "notifications"]) => {
            home.notices.remove(None);
            Ok(json!({}))
        }
        (Method::Delete, ["v1", "notifications", id]) => {
            let id = id
                .parse()
                .map_err(|_| (400, "Notification inconnue.".to_owned()));
            id.map(|id| {
                home.notices.remove(Some(id));
                json!({})
            })
        }

        // Chaînes suivies : partageurs suivis par leur clé.
        (Method::Get, ["v1", "chaines"]) => {
            let cat = home.readers.get();
            Ok(json!({ "items": home.channels.view(&cat) }))
        }
        (Method::Post, ["v1", "chaines"]) => {
            #[derive(Deserialize)]
            struct Add {
                publisher: String,
                #[serde(default)]
                name: String,
            }
            body::<Add>(request).and_then(|a| {
                let own = !home
                    .readers
                    .get()
                    .signed_by(&a.publisher.to_ascii_lowercase())
                    .unwrap_or_default()
                    .is_empty();
                if own {
                    return Err((400, "Ce sont vos propres fiches.".to_owned()));
                }
                home.channels
                    .add(&a.publisher, &a.name, crate::import::text::now())
                    .map_err(|e| (400, e))?;
                Ok(json!({}))
            })
        }
        (Method::Post, ["v1", "chaines", "vues"]) => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Seen {
                publisher: Option<String>,
            }
            body::<Seen>(request).map(|s| {
                home.channels
                    .mark_seen(s.publisher.as_deref(), crate::import::text::now());
                json!({})
            })
        }
        (Method::Post, ["v1", "chaines", key, "prevenir"]) => {
            #[derive(Deserialize)]
            struct Notify {
                on: bool,
            }
            body::<Notify>(request).and_then(|n| {
                if home.channels.set_notify(key, n.on) {
                    Ok(json!({}))
                } else {
                    Err((404, "Chaîne inconnue.".to_owned()))
                }
            })
        }
        (Method::Delete, ["v1", "chaines", key]) => {
            Ok(json!({ "found": home.channels.remove(key) }))
        }
        // Rangement façon Plex / Jellyfin (Réglages › Téléchargements).
        (Method::Get, ["v1", "rangement"]) => Ok(library_view(home, None)),
        (Method::Put, ["v1", "rangement"]) => {
            body::<super::library::Config>(request).and_then(|c| {
                home.library.set_config(c).map_err(|e| (400, e))?;
                Ok(library_view(home, None))
            })
        }
        // Exemples d'un réglage pas encore enregistré.
        (Method::Post, ["v1", "rangement", "apercu"]) => {
            body::<super::library::Config>(request).map(|c| library_view(home, Some(c)))
        }
        (Method::Post, ["v1", "rangement", "ranger-tout"]) => {
            let mut total = super::library::Outcome::default();
            let mut torrents = 0;
            for item in home
                .engine
                .list()
                .iter()
                .filter(|i| matches!(i.state, "termine" | "partage_fini"))
            {
                if let Some(o) = home.organize(item) {
                    torrents += 1;
                    total.linked += o.linked;
                    total.already += o.already;
                    total.failed.extend(o.failed);
                }
            }
            if total.linked > 0 {
                home.refresh_media_server();
            }
            total.failed.truncate(20);
            Ok(json!({ "torrents": torrents, "outcome": total }))
        }
        (Method::Post, ["v1", "rangement", "serveur"]) => home
            .rt
            .block_on(home.library.refresh_server())
            .map(|()| json!({}))
            .map_err(|e| (502, e.to_string())),
        // Statistiques personnelles : `?jours=7|30|365|0` (0 : tout).
        (Method::Get, ["v1", "statistiques"]) => {
            let days = query
                .split('&')
                .find_map(|kv| kv.strip_prefix("jours="))
                .and_then(|d| d.parse::<u32>().ok())
                .unwrap_or(30);
            Ok(json!(home.stats.report(days, crate::import::text::now())))
        }
        // Alertes par mot-clé (onglet « Alertes » de Demandes).
        (Method::Get, ["v1", "alertes"]) => {
            let cat = home.readers.get();
            Ok(json!({ "items": home.alerts.view(&cat), "max": super::alerts::MAX }))
        }
        (Method::Post, ["v1", "alertes"]) => {
            body::<super::alerts::AlertInput>(request).and_then(|a| {
                let alert = home
                    .alerts
                    .add(a, crate::import::text::now())
                    .map_err(|e| (400, e))?;
                Ok(json!(alert))
            })
        }
        (Method::Post, ["v1", "alertes", "vues"]) => {
            #[derive(Deserialize, Default)]
            #[serde(default)]
            struct Seen {
                id: Option<u32>,
            }
            body::<Seen>(request).map(|s| {
                home.alerts.mark_seen(s.id, crate::import::text::now());
                json!({})
            })
        }
        (Method::Put, ["v1", "alertes", id]) => match id.parse::<u32>() {
            Ok(id) => body::<super::alerts::AlertInput>(request).and_then(|a| {
                home.alerts.update(id, a).map_err(|e| (400, e))?;
                Ok(json!({}))
            }),
            Err(_) => Err((404, "Alerte introuvable.".to_owned())),
        },
        (Method::Delete, ["v1", "alertes", id]) => match id.parse::<u32>() {
            Ok(id) => Ok(json!({ "found": home.alerts.remove(id) })),
            Err(_) => Err((404, "Alerte introuvable.".to_owned())),
        },
        (Method::Get, ["v1", "suivis"]) => Ok(follows(home)),
        (Method::Post, ["v1", "suivis"]) => {
            #[derive(Deserialize)]
            struct Add {
                work: String,
                #[serde(default)]
                title: String,
            }
            body::<Add>(request).and_then(|a| {
                let cat = home.readers.get();
                home.follows
                    .add(&a.work, &a.title, &cat)
                    .map_err(|e| (400, e))?;
                Ok(json!({}))
            })
        }
        (Method::Post, ["v1", "suivis", "vus"]) => {
            home.follows.clear_fresh();
            Ok(json!({}))
        }
        (Method::Get, ["v1", "suivis", "saisons"]) => Ok(seasons_report(home)),
        (Method::Get, ["v1", "suivis", "fond", work]) => match home.backdrop(work) {
            Some(bytes) => Ok(json!({ "image_hex": hex::encode(bytes) })),
            None => Ok(json!({ "image_hex": null })),
        },
        (Method::Put, ["v1", "suivis", work]) => {
            #[derive(Deserialize)]
            struct Set {
                quality: String,
                auto: bool,
            }
            body::<Set>(request).and_then(|s| {
                home.follows
                    .configure(work, &s.quality, s.auto)
                    .map_err(|e| (400, e))?;
                Ok(json!({}))
            })
        }
        (Method::Delete, ["v1", "suivis", work]) => {
            home.follows.remove(work);
            Ok(json!({}))
        }

        (Method::Get, ["v1", "objectifs"]) => {
            let live = home.live();
            let report = home
                .goals
                .report(&home.engine.list(), &|id| live.contains(id));
            serde_json::to_value(report).map_err(|_| (500, "Erreur interne du service.".into()))
        }
        (Method::Put, ["v1", "objectifs"]) => body::<goals::Rules>(request).and_then(|r| {
            home.goals.set_rules(r).map_err(|e| (400, e))?;
            Ok(json!({}))
        }),
        (Method::Put, ["v1", "objectifs", id]) if is_hash(id) => body::<goals::Target>(request)
            .map(|t| {
                home.goals.set_override(id, Some(t));
                json!({})
            }),
        (Method::Delete, ["v1", "objectifs", id]) if is_hash(id) => {
            home.goals.set_override(id, None);
            Ok(json!({}))
        }

        (Method::Get, ["v1", "doublons"]) => Ok(json!(super::duplicates::groups(home.owned()))),
        (Method::Get, ["v1", "doublons", "fiche", id]) => {
            let (name, work) = {
                let cat = home.readers.get();
                let detail = cat.get(id).ok().flatten();
                let name = detail
                    .as_ref()
                    .map(|d| {
                        let b = &d.listing.body;
                        b.details
                            .get("torrent")
                            .cloned()
                            .unwrap_or_else(|| b.title.clone())
                    })
                    .unwrap_or_default();
                (name, detail.and_then(|d| d.work))
            };
            let owned = home.owned();
            Ok(json!(super::duplicates::already(
                &owned,
                &name,
                work.as_deref()
            )))
        }

        (Method::Get, ["v1", "demandes"]) => {
            let cat = home.readers.get();
            Ok(json!(home.wishes.board(&cat)))
        }
        (Method::Get, ["v1", "demandes", "recherche"]) => {
            let q = query.strip_prefix("q=").map(decode).unwrap_or_default();
            if q.trim().chars().count() < 2 {
                Ok(json!([]))
            } else {
                tmdb()
                    .and_then(|t| ask(home, tmdb_extra::search(&t, &q)))
                    .map(|l| json!(l))
            }
        }
        (Method::Post, ["v1", "demandes"]) => {
            #[derive(Deserialize)]
            struct Ask {
                kind: String,
                tmdb: u64,
                #[serde(default)]
                pseudo: String,
            }
            body::<Ask>(request).and_then(|a| {
                let t = tmdb()?;
                let c = ask(home, tmdb_extra::work(&t, &a.kind, a.tmdb))?;
                let poster = c.poster_hex.and_then(|h| hex::decode(h).ok());
                home.wishes
                    .add(&c.kind, c.tmdb, &c.title, c.year, poster, &a.pseudo)
                    .map_err(|e| (400, e))?;
                let cat = home.readers.get();
                Ok(json!(home.wishes.board(&cat)))
            })
        }
        (Method::Delete, ["v1", "demandes", work]) => {
            home.wishes.withdraw(work);
            Ok(json!({}))
        }
        _ => return None,
    };
    Some(reply)
}

fn is_hash(id: &str) -> bool {
    id.len() == 40 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// TMDB avec la clé de l'utilisateur ; sans clé, un message qui dit où l'ajouter.
fn tmdb() -> Result<crate::tmdb::Tmdb, (u16, String)> {
    crate::tmdb::Tmdb::from_keychain().ok_or((
        409,
        "Ajoutez votre clé TMDB dans Réglages › Clés API pour chercher un film ou une série."
            .to_owned(),
    ))
}

fn ask<T>(
    home: &Home,
    run: impl std::future::Future<Output = anyhow::Result<T>>,
) -> Result<T, (u16, String)> {
    home.rt.block_on(run).map_err(|_| {
        (
            502,
            "TMDB ne répond pas, réessayez dans un instant.".to_owned(),
        )
    })
}

/// Séries suivies, avec leur dernier épisode au catalogue, et séries des
/// téléchargements qu'on pourrait suivre.
fn follows(home: &Home) -> serde_json::Value {
    let list = home.follows.all();
    let owned = home.owned();
    let cat = home.readers.get();
    let items: Vec<_> = list
        .iter()
        .map(|f| {
            let listings = cat.work_listings(&f.work).unwrap_or_default();
            let latest = listings
                .iter()
                .filter_map(|x| super::episodes::parse(&x.name).map(|(s, e)| ((s, e), x)))
                .max_by_key(|((s, e), _)| (*s, e.unwrap_or(0)))
                .map(|((s, e), x)| json!({ "episode": super::episodes::key(s, e), "fiche": x.id }));
            json!({
                "work": f.work, "title": f.title, "cover": f.cover,
                "quality": f.quality, "auto": f.auto, "fresh": f.fresh,
                "torrents": listings.len(), "latest": latest, "show": f.show,
            })
        })
        .collect();
    let mut suggested: Vec<serde_json::Value> = Vec::new();
    for item in owned
        .iter()
        .filter(|o| o.work.as_deref().is_some_and(|w| w.starts_with("tv:")))
    {
        let work = item.work.clone().unwrap_or_default();
        if home.follows.is_followed(&work) || suggested.iter().any(|s| s["work"] == work) {
            continue;
        }
        let cover = cat.work_cover(&work).ok().flatten();
        let title = cover
            .as_deref()
            .and_then(|c| cat.title_of(c).ok().flatten())
            .map(|(t, _)| crate::release_name::parse(&t).title)
            .unwrap_or_else(|| item.name.clone());
        suggested.push(json!({ "work": work, "title": title, "cover": cover }));
    }
    json!({ "items": items, "suggested": suggested })
}

fn seasons_report(home: &Home) -> serde_json::Value {
    let owned = Home::owned_episodes(&home.owned());
    let cat = home.readers.get();
    let list: Vec<seasons::Series> = home
        .follows
        .all()
        .iter()
        .map(|f| {
            let listings = cat.work_listings(&f.work).unwrap_or_default();
            let have = owned.get(&f.work).cloned().unwrap_or_default();
            seasons::report(f, &listings, &have)
        })
        .collect();
    json!(list)
}

/// Décodage d'un paramètre d'adresse (`%xx` et `+`).
fn decode(raw: &str) -> String {
    let mut out = Vec::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' if i + 2 < bytes.len() => {
                let pair = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                match u8::from_str_radix(pair, 16) {
                    Ok(b) => {
                        out.push(b);
                        i += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).chars().take(100).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn search_decoding() {
        assert_eq!(super::decode("la+casa%20de%20papel"), "la casa de papel");
        assert_eq!(super::decode("caf%C3%A9"), "café");
        assert_eq!(super::decode("100%"), "100%");
    }
}

/// Réglages du rangement pour l'interface, sans le jeton du serveur.
fn library_view(home: &Home, draft: Option<super::library::Config>) -> serde_json::Value {
    let mut config = draft.unwrap_or_else(|| home.library.config());
    let has_token = !home.library.config().server.token.is_empty();
    config.server.token.clear();
    let download_dir = home
        .settings
        .read()
        .map(|s| s.download_dir.clone())
        .unwrap_or_default();
    json!({
        "config": config,
        "has_token": has_token,
        "root": config.root_dir(&download_dir),
        "examples": super::library::examples(&config),
    })
}
