//! Envoi d'une vidéo téléchargée sur une télé du réseau local (DLNA /
//! UPnP) : recherche des télés, allumage d'une télé en veille
//! (Wake-on-LAN), adresse secrète servie à la télé, commandes de lecture.
//! Tout reste sur le réseau local ; rien ne passe par Internet.

mod control;
pub(crate) mod discover;
mod http;
pub mod serve;
mod wake;

#[cfg(test)]
mod essai;

use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};

use crate::api::{body, Reply};
use crate::torrent::files::kind_of;
use crate::torrent::Engine;
pub use discover::Tv;

/// Attente au plus d'une télé qu'on vient d'allumer.
const WAKE_WAIT: Duration = Duration::from_secs(40);

/// Télés déjà vues, gardées pour pouvoir les allumer plus tard.
static KNOWN: Mutex<Vec<Tv>> = Mutex::new(Vec::new());

fn file() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join("televiseurs.json")
}

fn known() -> Vec<Tv> {
    let mut k = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if k.is_empty() {
        *k = std::fs::read(file())
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
    }
    k.clone()
}

fn remember(found: &[Tv]) -> Vec<Tv> {
    let mut all: Vec<Tv> = known()
        .into_iter()
        .map(|mut t| {
            t.online = false;
            t
        })
        .collect();
    for tv in found {
        match all.iter_mut().find(|t| t.id == tv.id) {
            Some(t) => {
                let mac = tv.mac.clone().or(t.mac.take());
                *t = tv.clone();
                t.mac = mac;
            }
            None => all.push(tv.clone()),
        }
    }
    all.sort_by(|a, b| b.online.cmp(&a.online).then(a.name.cmp(&b.name)));
    if let Ok(raw) = serde_json::to_vec_pretty(&all) {
        let _ = std::fs::write(file(), raw);
    }
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = all.clone();
    all
}

fn find(id: &str) -> Result<Tv, (u16, String)> {
    known()
        .into_iter()
        .find(|t| t.id == id)
        .ok_or((404, "Télé inconnue : relancez la recherche.".to_owned()))
}

/// Allume la télé si besoin et attend qu'elle réponde.
fn reach(tv: Tv) -> anyhow::Result<Tv> {
    if let Ok(fresh) = discover::describe(&tv.location) {
        return Ok(fresh);
    }
    let mac = tv.mac.clone().ok_or_else(|| {
        anyhow::anyhow!(
            "« {} » ne répond pas. Allumez-la : Veldra ne connaît pas encore son adresse \
             matérielle pour l'allumer à distance.",
            tv.name
        )
    })?;
    wake::wake(&mac, &discover::local_ips())?;
    let end = Instant::now() + WAKE_WAIT;
    while Instant::now() < end {
        std::thread::sleep(Duration::from_secs(3));
        if let Ok(fresh) = discover::describe(&tv.location) {
            // Le temps que son lecteur démarre.
            std::thread::sleep(Duration::from_secs(4));
            return Ok(fresh);
        }
    }
    anyhow::bail!(
        "« {} » ne s'est pas allumée. Vérifiez que l'option « Allumer via le réseau » \
         (Wi-Fi/LAN) est activée sur la télé, ou allumez-la à la main.",
        tv.name
    )
}

/// `compat` : langue du son de la copie lisible à envoyer, si elle est prête.
fn send(
    engine: &Engine,
    tv: Tv,
    torrent: &str,
    index: usize,
    compat: Option<&str>,
) -> anyhow::Result<String> {
    if let Some(lang) = compat {
        anyhow::ensure!(
            crate::compat::ready(torrent, index, lang).is_some(),
            "La version compatible n'est pas encore prête."
        );
    }
    let files = engine.files(torrent)?;
    let file = files
        .get(index)
        .ok_or_else(|| anyhow::anyhow!("Fichier introuvable."))?;
    let (kind, mime) = kind_of(std::path::Path::new(&file.path));
    anyhow::ensure!(
        matches!(kind, "video" | "audio"),
        "Seules les vidéos et la musique s'envoient sur la télé."
    );
    let tv = reach(tv)?;
    remember(std::slice::from_ref(&tv));
    let local = discover::local_ip_for(tv.ip)
        .ok_or_else(|| anyhow::anyhow!("Ce PC n'est pas sur le même réseau que la télé."))?;
    let port = serve::ensure(engine)?;
    let name = file.path.rsplit('/').next().unwrap_or("video");
    let url = format!(
        "http://{local}:{port}/{}/{}",
        serve::grant(torrent, index, compat),
        url::form_urlencoded::byte_serialize(name.as_bytes()).collect::<String>()
    );
    let mime = if compat.is_some() {
        "video/mp4"
    } else {
        mime.unwrap_or("video/mp4")
    };
    control::play_url(&tv.control, &url, name, mime)?;
    Ok(tv.name)
}

pub fn route(engine: &Engine, request: &mut Request) -> Option<Reply> {
    let url = request.url().to_owned();
    let path: Vec<&str> = url
        .strip_prefix("/v1/tele")?
        .trim_start_matches('/')
        .split('/')
        .collect();
    let bad = |e: anyhow::Error| (400, e.to_string());
    let reply = match (request.method().clone(), path.as_slice()) {
        (Method::Get, [""]) => Ok(json!({ "tvs": known() })),
        (Method::Post, ["chercher"]) => Ok(json!({ "tvs": remember(&discover::search()) })),
        (Method::Post, ["envoyer"]) => (|| {
            #[derive(Deserialize)]
            struct Ask {
                tv: String,
                torrent: String,
                index: usize,
                #[serde(default)]
                compat: Option<String>,
            }
            let ask: Ask = body(request)?;
            let tv = find(&ask.tv)?;
            let name =
                send(engine, tv, &ask.torrent, ask.index, ask.compat.as_deref()).map_err(bad)?;
            Ok(json!({ "tv": name }))
        })(),
        (Method::Post, ["commande"]) => (|| {
            #[derive(Deserialize)]
            struct Ask {
                tv: String,
                action: String,
            }
            let ask: Ask = body(request)?;
            let tv = find(&ask.tv)?;
            match ask.action.as_str() {
                "lecture" => control::play(&tv.control),
                "pause" => control::pause(&tv.control),
                "stop" => control::stop(&tv.control),
                _ => return Err((404, "Commande inconnue.".to_owned())),
            }
            .map_err(bad)?;
            Ok(json!({}))
        })(),
        _ => Err((404, "Route inconnue.".to_owned())),
    };
    Some(reply)
}
