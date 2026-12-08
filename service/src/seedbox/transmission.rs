//! Transmission RPC : authentification HTTP Basic et en-tête
//! `X-Transmission-Session-Id` (renvoyé avec une réponse 409).

use reqwest::StatusCode;
use serde::Deserialize;
use serde_json::{json, Value};

use super::{
    bad_login, net_error, ratio, session, set_session, Answer, Ask, Details, Login, Status, Torrent,
};

const HEADER: &str = "X-Transmission-Session-Id";

#[derive(Deserialize)]
struct Reply<T> {
    result: String,
    #[serde(default = "Option::default")]
    arguments: Option<T>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Item {
    #[serde(default)]
    hash_string: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    total_size: u64,
    #[serde(default)]
    percent_done: f64,
    #[serde(default)]
    rate_download: u64,
    #[serde(default)]
    rate_upload: u64,
    #[serde(default)]
    upload_ratio: f64,
    #[serde(default)]
    status: i64,
    #[serde(default)]
    error: i64,
}

/// Contenu d'un torrent, pour le publier.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Full {
    #[serde(default)]
    hash_string: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    total_size: u64,
    #[serde(default)]
    percent_done: f64,
    #[serde(default)]
    is_private: Option<bool>,
    #[serde(default)]
    files: Vec<FullFile>,
    #[serde(default)]
    trackers: Vec<FullTracker>,
}

#[derive(Deserialize, Default)]
struct FullFile {
    #[serde(default)]
    name: String,
    #[serde(default)]
    length: u64,
}

#[derive(Deserialize, Default)]
struct FullTracker {
    #[serde(default)]
    announce: String,
}

#[derive(Deserialize, Default)]
struct FullList {
    #[serde(default)]
    torrents: Vec<Full>,
}

#[derive(Deserialize, Default)]
struct Torrents {
    #[serde(default)]
    torrents: Vec<Item>,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Stats {
    #[serde(default)]
    download_speed: u64,
    #[serde(default)]
    upload_speed: u64,
    #[serde(default, rename = "cumulative-stats")]
    cumulative: Cumulative,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Cumulative {
    #[serde(default)]
    uploaded_bytes: u64,
    #[serde(default)]
    downloaded_bytes: u64,
}

pub(super) async fn run(login: &Login<'_>, ask: Ask<'_>) -> Result<Answer, String> {
    match ask {
        Ask::Add(magnet) => {
            call::<Value>(login, "torrent-add", json!({ "filename": magnet })).await?;
            Ok(Answer::Added)
        }
        Ask::Details(hash) => {
            let fields = [
                "hashString",
                "name",
                "totalSize",
                "percentDone",
                "isPrivate",
                "files",
                "trackers",
            ];
            let list: FullList = call(
                login,
                "torrent-get",
                json!({ "ids": [hash], "fields": fields }),
            )
            .await?;
            let full = list
                .torrents
                .into_iter()
                .next()
                .ok_or("Ce torrent n'est plus sur la seedbox.")?;
            Ok(Answer::Details(details(full)))
        }
        Ask::Status => {
            let fields = [
                "hashString",
                "name",
                "totalSize",
                "percentDone",
                "rateDownload",
                "rateUpload",
                "uploadRatio",
                "status",
                "error",
            ];
            let list: Torrents = call(login, "torrent-get", json!({ "fields": fields })).await?;
            let stats: Stats = call(login, "session-stats", json!({})).await?;
            let free = free_space(login).await;
            Ok(Answer::Status(status(list, stats, free)))
        }
    }
}

/// Place libre du dossier de téléchargement (facultatif : ancien Transmission).
async fn free_space(login: &Login<'_>) -> Option<u64> {
    let session: Value = call(login, "session-get", json!({ "fields": ["download-dir"] }))
        .await
        .ok()?;
    let dir = session.get("download-dir")?.as_str()?.to_owned();
    let free: Value = call(login, "free-space", json!({ "path": dir }))
        .await
        .ok()?;
    free.get("size-bytes")?.as_u64()
}

async fn call<T: serde::de::DeserializeOwned + Default>(
    login: &Login<'_>,
    method: &str,
    arguments: Value,
) -> Result<T, String> {
    let url = login.url("transmission/rpc")?;
    let body = json!({ "method": method, "arguments": arguments });
    for _ in 0..3 {
        let mut req = login.client.post(url.clone()).json(&body);
        if !login.user.is_empty() || !login.password.is_empty() {
            req = req.basic_auth(login.user, Some(login.password));
        }
        if let Some(id) = session() {
            req = req.header(HEADER, id);
        }
        let reply = req.send().await.map_err(net_error)?;
        match reply.status() {
            StatusCode::CONFLICT => {
                let id = reply
                    .headers()
                    .get(HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(str::to_owned);
                if id.is_none() {
                    return Err("Réponse inattendue : est-ce bien Transmission ?".into());
                }
                set_session(id);
            }
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(bad_login()),
            s if !s.is_success() => return Err(format!("La seedbox a répondu {s}.")),
            _ => {
                let parsed: Reply<T> = reply.json().await.map_err(net_error)?;
                if parsed.result != "success" {
                    return Err(format!("Transmission : {}", parsed.result));
                }
                return Ok(parsed.arguments.unwrap_or_default());
            }
        }
    }
    Err("Transmission refuse la session.".into())
}

fn status(list: Torrents, stats: Stats, free: Option<u64>) -> Status {
    let c = stats.cumulative;
    let mut torrents: Vec<Torrent> = list
        .torrents
        .into_iter()
        .map(|t| Torrent {
            hash: t.hash_string,
            name: t.name,
            size: t.total_size,
            progress: t.percent_done.clamp(0.0, 1.0),
            down_bps: t.rate_download,
            up_bps: t.rate_upload,
            ratio: t.upload_ratio.max(0.0),
            published: false,
            state: if t.error != 0 {
                "erreur"
            } else {
                state(t.status)
            },
        })
        .collect();
    torrents.sort_by_key(|a| a.name.to_lowercase());
    Status {
        down_bps: stats.download_speed,
        up_bps: stats.upload_speed,
        free_bytes: free,
        uploaded: c.uploaded_bytes,
        downloaded: c.downloaded_bytes,
        ratio: ratio(c.uploaded_bytes, c.downloaded_bytes),
        torrents,
    }
}

fn details(t: Full) -> Details {
    Details {
        hash: t.hash_string.to_ascii_lowercase(),
        name: t.name,
        size: t.total_size,
        progress: t.percent_done.clamp(0.0, 1.0),
        private: t.is_private,
        trackers: t.trackers.into_iter().map(|t| t.announce).collect(),
        files: t.files.into_iter().map(|f| (f.name, f.length)).collect(),
    }
}

fn state(code: i64) -> &'static str {
    match code {
        0 => "pause",
        1 | 2 => "verification",
        3 | 5 => "attente",
        4 => "telechargement",
        _ => "partage",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_are_read() {
        let raw = r#"{"torrents":[{"hashString":"ABCD","name":"Album","totalSize":30,"percentDone":1,
            "isPrivate":false,"files":[{"name":"Album/01.flac","length":30,"bytesCompleted":30}],
            "trackers":[{"announce":"udp://t.example:80/announce","id":0,"tier":0}]}]}"#;
        let list: FullList = serde_json::from_str(raw).unwrap();
        let d = details(list.torrents.into_iter().next().unwrap());
        assert_eq!(d.hash, "abcd");
        assert_eq!(d.private, Some(false));
        assert_eq!(d.files, [("Album/01.flac".to_owned(), 30)]);
        assert_eq!(d.trackers, ["udp://t.example:80/announce"]);
    }

    #[test]
    fn rpc_is_read() {
        let list: Reply<Torrents> = serde_json::from_str(
            r#"{"result":"success","arguments":{"torrents":[{"hashString":"ab","name":"Série","totalSize":9,"percentDone":1,"rateDownload":0,"rateUpload":5,"uploadRatio":3.1,"status":6,"error":0}]}}"#,
        )
        .unwrap();
        let stats: Reply<Stats> = serde_json::from_str(
            r#"{"result":"success","arguments":{"downloadSpeed":1,"uploadSpeed":2,"cumulative-stats":{"uploadedBytes":30,"downloadedBytes":10}}}"#,
        )
        .unwrap();
        let st = status(list.arguments.unwrap(), stats.arguments.unwrap(), Some(7));
        assert_eq!(st.torrents[0].state, "partage");
        assert_eq!(st.ratio, Some(3.0));
        assert_eq!(st.up_bps, 2);
    }
}
