//! Deluge (web interface, JSON-RPC on `/json`): connection by the cookie
//! `_session_id`, then attachment to the daemon if it is not already.

use std::collections::HashMap;

use reqwest::header::{COOKIE, SET_COOKIE};
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    bad_login, net_error, ratio, session, set_session, Answer, Ask, Details, Login, Status, Torrent,
};

const FIELDS: [&str; 9] = [
    "name",
    "total_size",
    "progress",
    "download_payload_rate",
    "upload_payload_rate",
    "ratio",
    "state",
    "total_uploaded",
    "all_time_download",
];

const DETAIL_FIELDS: [&str; 6] = [
    "name",
    "total_size",
    "progress",
    "private",
    "files",
    "trackers",
];

/// Content of a torrent, to publish it.
#[derive(Deserialize, Default)]
struct Full {
    #[serde(default)]
    name: String,
    #[serde(default)]
    total_size: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    private: Option<bool>,
    #[serde(default)]
    files: Vec<FullFile>,
    #[serde(default)]
    trackers: Vec<FullTracker>,
}

#[derive(Deserialize, Default)]
struct FullFile {
    #[serde(default)]
    path: String,
    #[serde(default)]
    size: i64,
}

#[derive(Deserialize, Default)]
struct FullTracker {
    #[serde(default)]
    url: String,
}

#[derive(Deserialize, Default)]
struct Ui {
    #[serde(default)]
    torrents: Option<HashMap<String, Item>>,
    #[serde(default)]
    stats: UiStats,
}

#[derive(Deserialize, Default)]
struct UiStats {
    #[serde(default)]
    download_rate: f64,
    #[serde(default)]
    upload_rate: f64,
    free_space: Option<i64>,
}

#[derive(Deserialize, Default)]
struct Item {
    #[serde(default)]
    name: String,
    #[serde(default)]
    total_size: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    download_payload_rate: f64,
    #[serde(default)]
    upload_payload_rate: f64,
    #[serde(default)]
    ratio: f64,
    #[serde(default)]
    state: String,
    #[serde(default)]
    total_uploaded: i64,
    #[serde(default)]
    all_time_download: i64,
}

pub(super) async fn run(login: &Login<'_>, ask: Ask<'_>) -> Result<Answer, String> {
    let cookie = match session() {
        Some(c)
            if call(login, &c, "auth.check_session", json!([])).await.ok() == Some(json!(true)) =>
        {
            c
        }
        _ => connect(login).await?,
    };
    attach(login, &cookie).await?;
    match ask {
        Ask::Add(magnet) => {
            call(
                login,
                &cookie,
                "core.add_torrent_magnet",
                json!([magnet, {}]),
            )
            .await?;
            Ok(Answer::Added)
        }
        Ask::Details(hash) => {
            let raw = call(
                login,
                &cookie,
                "core.get_torrent_status",
                json!([hash, DETAIL_FIELDS]),
            )
            .await?;
            // Unknown fingerprint: Deluge answers an empty object.
            let full: Full = serde_json::from_value(raw)
                .map_err(|_| "Réponse inattendue de Deluge.".to_owned())?;
            if full.name.is_empty() {
                return Err("Ce torrent n'est plus sur la seedbox.".into());
            }
            Ok(Answer::Details(details(hash, full)))
        }
        Ask::Status => {
            let raw = call(login, &cookie, "web.update_ui", json!([FIELDS, {}])).await?;
            let ui: Ui = serde_json::from_value(raw)
                .map_err(|_| "Réponse inattendue de Deluge.".to_owned())?;
            Ok(Answer::Status(status(ui)))
        }
    }
}

async fn connect(login: &Login<'_>) -> Result<String, String> {
    let reply = login
        .client
        .post(login.url("json")?)
        .json(&json!({ "method": "auth.login", "params": [login.password], "id": 1 }))
        .send()
        .await
        .map_err(net_error)?;
    let cookie = reply
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|v| {
            v.split(';')
                .next()
                .filter(|c| c.trim_start().starts_with("_session_id="))
        })
        .map(|c| c.trim().to_owned());
    let body: Value = reply.json().await.map_err(net_error)?;
    match cookie {
        Some(c) if body.get("result") == Some(&json!(true)) => {
            set_session(Some(c.clone()));
            Ok(c)
        }
        _ => Err(bad_login()),
    }
}

/// The Deluge web interface must be linked to a daemon: we take the first one.
async fn attach(login: &Login<'_>, cookie: &str) -> Result<(), String> {
    if call(login, cookie, "web.connected", json!([])).await? == json!(true) {
        return Ok(());
    }
    let hosts = call(login, cookie, "web.get_hosts", json!([])).await?;
    let id = hosts
        .get(0)
        .and_then(|h| h.get(0))
        .and_then(Value::as_str)
        .ok_or("Deluge n'a aucun démon à qui se connecter.")?
        .to_owned();
    call(login, cookie, "web.connect", json!([id])).await?;
    Ok(())
}

async fn call(
    login: &Login<'_>,
    cookie: &str,
    method: &str,
    params: Value,
) -> Result<Value, String> {
    let reply = login
        .client
        .post(login.url("json")?)
        .header(COOKIE, cookie)
        .json(&json!({ "method": method, "params": params, "id": 2 }))
        .send()
        .await
        .map_err(net_error)?;
    if !reply.status().is_success() {
        return Err(format!("La seedbox a répondu {}.", reply.status()));
    }
    let body: Value = reply.json().await.map_err(net_error)?;
    if let Some(err) = body.get("error").filter(|e| !e.is_null()) {
        if err.get("code").and_then(Value::as_i64) == Some(1) {
            set_session(None);
            return Err(bad_login());
        }
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("erreur inconnue");
        return Err(format!("Deluge : {msg}"));
    }
    Ok(body.get("result").cloned().unwrap_or(Value::Null))
}

fn status(ui: Ui) -> Status {
    let (mut up, mut down) = (0u64, 0u64);
    let mut torrents: Vec<Torrent> = ui
        .torrents
        .unwrap_or_default()
        .into_iter()
        .map(|(hash, t)| {
            up += t.total_uploaded.max(0) as u64;
            down += t.all_time_download.max(0) as u64;
            Torrent {
                hash,
                name: t.name,
                size: t.total_size.max(0) as u64,
                progress: (t.progress / 100.0).clamp(0.0, 1.0),
                down_bps: t.download_payload_rate.max(0.0) as u64,
                up_bps: t.upload_payload_rate.max(0.0) as u64,
                ratio: t.ratio.max(0.0),
                published: false,
                state: state(&t.state),
            }
        })
        .collect();
    torrents.sort_by_key(|a| a.name.to_lowercase());
    Status {
        down_bps: ui.stats.download_rate.max(0.0) as u64,
        up_bps: ui.stats.upload_rate.max(0.0) as u64,
        free_bytes: ui.stats.free_space.and_then(|f| u64::try_from(f).ok()),
        uploaded: up,
        downloaded: down,
        ratio: ratio(up, down),
        torrents,
    }
}

fn details(hash: &str, t: Full) -> Details {
    Details {
        hash: hash.to_owned(),
        name: t.name,
        size: t.total_size.max(0) as u64,
        progress: (t.progress / 100.0).clamp(0.0, 1.0),
        private: t.private,
        trackers: t.trackers.into_iter().map(|t| t.url).collect(),
        files: t
            .files
            .into_iter()
            .map(|f| (f.path, f.size.max(0) as u64))
            .collect(),
    }
}

fn state(raw: &str) -> &'static str {
    match raw {
        "Seeding" => "partage",
        "Paused" => "pause",
        "Checking" | "Moving" => "verification",
        "Queued" | "Allocating" => "attente",
        "Error" => "erreur",
        _ => "telechargement",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_read() {
        let raw = r#"{"name":"Livre","total_size":12,"progress":100.0,"private":true,
            "files":[{"index":0,"path":"Livre/livre.epub","size":12,"offset":0}],
            "trackers":[{"url":"https://t.example/abc/announce","tier":0}]}"#;
        let d = details("ab", serde_json::from_str(raw).unwrap());
        assert_eq!(d.private, Some(true));
        assert_eq!(d.progress, 1.0);
        assert_eq!(d.files, [("Livre/livre.epub".to_owned(), 12)]);
    }

    #[test]
    fn update_ui_is_read() {
        let ui: Ui = serde_json::from_str(
            r#"{"torrents":{"h1":{"name":"Album","total_size":50,"progress":40.0,"download_payload_rate":1.0,"upload_payload_rate":2.0,"ratio":0.5,"state":"Downloading","total_uploaded":5,"all_time_download":10}},
                "stats":{"download_rate":12.0,"upload_rate":3.0,"free_space":1000}}"#,
        )
        .unwrap();
        let st = status(ui);
        assert_eq!(st.torrents[0].progress, 0.4);
        assert_eq!(st.free_bytes, Some(1000));
        assert_eq!(st.ratio, Some(0.5));
    }
}
