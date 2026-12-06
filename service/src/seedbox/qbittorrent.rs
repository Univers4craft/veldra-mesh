//! qBittorrent WebUI (API v2) : connexion par cookie `SID`.

use std::collections::HashMap;

use reqwest::header::{COOKIE, SET_COOKIE};
use reqwest::StatusCode;
use serde::Deserialize;

use super::{
    bad_login, net_error, ratio, session, set_session, Answer, Ask, Login, Status, Torrent,
};

#[derive(Deserialize, Default)]
struct MainData {
    #[serde(default)]
    torrents: HashMap<String, Item>,
    #[serde(default)]
    server_state: Server,
}

#[derive(Deserialize, Default)]
struct Server {
    #[serde(default)]
    dl_info_speed: u64,
    #[serde(default)]
    up_info_speed: u64,
    free_space_on_disk: Option<u64>,
    #[serde(default)]
    alltime_dl: u64,
    #[serde(default)]
    alltime_ul: u64,
}

#[derive(Deserialize, Default)]
struct Item {
    #[serde(default)]
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    progress: f64,
    #[serde(default)]
    dlspeed: u64,
    #[serde(default)]
    upspeed: u64,
    #[serde(default)]
    ratio: f64,
    #[serde(default)]
    state: String,
}

pub(super) async fn run(login: &Login<'_>, ask: Ask<'_>) -> Result<Answer, String> {
    for attempt in 0..2 {
        let cookie = match session() {
            Some(c) if attempt == 0 => c,
            _ => connect(login).await?,
        };
        let sent = match &ask {
            Ask::Status => login.client.get(login.url("api/v2/sync/maindata")?),
            Ask::Add(magnet) => login
                .client
                .post(login.url("api/v2/torrents/add")?)
                .form(&[("urls", *magnet)]),
        }
        .header(COOKIE, &cookie)
        .send()
        .await
        .map_err(net_error)?;
        if matches!(
            sent.status(),
            StatusCode::FORBIDDEN | StatusCode::UNAUTHORIZED
        ) {
            set_session(None);
            continue;
        }
        if !sent.status().is_success() {
            return Err(format!("La seedbox a répondu {}.", sent.status()));
        }
        return match ask {
            Ask::Add(_) => Ok(Answer::Added),
            Ask::Status => {
                let data: MainData = sent.json().await.map_err(net_error)?;
                Ok(Answer::Status(status(data)))
            }
        };
    }
    Err(bad_login())
}

async fn connect(login: &Login<'_>) -> Result<String, String> {
    let reply = login
        .client
        .post(login.url("api/v2/auth/login")?)
        .form(&[("username", login.user), ("password", login.password)])
        .send()
        .await
        .map_err(net_error)?;
    let code = reply.status();
    let cookie = session_cookie(
        reply
            .headers()
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok()),
    );
    let text = reply.text().await.unwrap_or_default();
    login_answer(code, cookie, &text)
}

/// Cookie de session posé par la WebUI : `SID` jusqu'à qBittorrent 4.x,
/// `QBT_SID_<port>` depuis la 5.x (plusieurs instances sur une machine).
fn session_cookie<'a>(headers: impl Iterator<Item = &'a str>) -> Option<String> {
    headers
        .filter_map(|v| v.split(';').next())
        .map(str::trim)
        .find(|c| {
            c.split_once('=').is_some_and(|(name, value)| {
                !value.is_empty() && (name == "SID" || name.starts_with("QBT_SID"))
            })
        })
        .map(str::to_owned)
}

/// Réponse de `auth/login` : « 200 Ok. » jusqu'à la 4.x, « 204 » sans corps
/// depuis la 5.x ; « Fails. » ou 401 pour un mauvais mot de passe ; 403 quand
/// la WebUI a banni l'adresse après trop d'échecs.
fn login_answer(code: StatusCode, cookie: Option<String>, text: &str) -> Result<String, String> {
    let text = text.trim();
    match (code, cookie) {
        (StatusCode::FORBIDDEN, _) => Err(
            "qBittorrent a bloqué cette adresse IP après trop d'essais ratés. \
             Attendez la fin du bannissement (1 h par défaut) ou redémarrez qBittorrent, \
             puis vérifiez l'identifiant et le mot de passe."
                .into(),
        ),
        (StatusCode::NOT_FOUND, _) => Err(
            "Pas de WebUI qBittorrent à cette adresse : vérifiez le port, le chemin \
             (/qbittorrent/ chez certains hébergeurs) et le logiciel choisi."
                .into(),
        ),
        (c, Some(cookie)) if c.is_success() && !text.starts_with("Fails") => {
            set_session(Some(cookie.clone()));
            Ok(cookie)
        }
        (c, None) if c.is_success() && text.starts_with("Ok") => Err(
            "qBittorrent accepte le mot de passe mais ne renvoie pas de cookie de session \
             (un proxy devant la WebUI le retire peut-être)."
                .into(),
        ),
        (c, _) if c.is_success() || c == StatusCode::UNAUTHORIZED => Err(bad_login()),
        (c, _) => Err(format!("La seedbox a répondu {c} à la connexion.")),
    }
}

fn status(data: MainData) -> Status {
    let s = data.server_state;
    let mut torrents: Vec<Torrent> = data
        .torrents
        .into_iter()
        .map(|(hash, t)| Torrent {
            hash,
            name: t.name,
            size: t.size.max(0) as u64,
            progress: t.progress.clamp(0.0, 1.0),
            down_bps: t.dlspeed,
            up_bps: t.upspeed,
            ratio: t.ratio.max(0.0),
            state: state(&t.state),
        })
        .collect();
    torrents.sort_by_key(|a| a.name.to_lowercase());
    Status {
        down_bps: s.dl_info_speed,
        up_bps: s.up_info_speed,
        free_bytes: s.free_space_on_disk,
        uploaded: s.alltime_ul,
        downloaded: s.alltime_dl,
        ratio: ratio(s.alltime_ul, s.alltime_dl),
        torrents,
    }
}

fn state(raw: &str) -> &'static str {
    match raw {
        "error" | "missingFiles" => "erreur",
        "uploading" | "stalledUP" | "forcedUP" => "partage",
        "pausedUP" | "pausedDL" | "stoppedUP" | "stoppedDL" => "pause",
        "checkingUP" | "checkingDL" | "checkingResumeData" | "moving" => "verification",
        "queuedUP" | "queuedDL" | "allocating" => "attente",
        _ => "telechargement",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cookie(headers: &[&str]) -> Option<String> {
        session_cookie(headers.iter().copied())
    }

    #[test]
    fn session_cookie_of_v4_and_v5() {
        assert_eq!(
            cookie(&["SID=abc; HttpOnly; path=/"]).as_deref(),
            Some("SID=abc")
        );
        assert_eq!(
            cookie(&[
                "other=1",
                "QBT_SID_8080=xyz; HttpOnly; SameSite=Lax; path=/"
            ])
            .as_deref(),
            Some("QBT_SID_8080=xyz")
        );
        assert_eq!(cookie(&["SID=; Max-Age=0"]), None);
        assert_eq!(cookie(&["PHPSESSID=1"]), None);
    }

    #[test]
    fn login_answers() {
        let sid = || Some("QBT_SID_8080=x".to_owned());
        // qBittorrent 5.x : 204 sans corps.
        assert_eq!(
            login_answer(StatusCode::NO_CONTENT, sid(), ""),
            sid().ok_or(String::new())
        );
        // qBittorrent 4.x : 200 « Ok. ».
        assert!(login_answer(StatusCode::OK, Some("SID=x".into()), "Ok.").is_ok());
        assert_eq!(
            login_answer(StatusCode::OK, None, "Fails."),
            Err(bad_login())
        );
        assert_eq!(
            login_answer(StatusCode::UNAUTHORIZED, None, "Unauthorized"),
            Err(bad_login())
        );
        assert!(login_answer(StatusCode::FORBIDDEN, None, "Forbidden")
            .unwrap_err()
            .contains("bloqué"));
        assert!(login_answer(StatusCode::NOT_FOUND, None, "")
            .unwrap_err()
            .contains("chemin"));
    }

    /// Essai réel contre une WebUI (par exemple qbittorrent-nox dans Docker) :
    /// `QBT_URL=http://172.17.0.3:8080/ QBT_USER=admin QBT_PASS=… cargo test -p veldrad live_webui -- --ignored`
    #[test]
    #[ignore]
    fn live_webui() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let base = url::Url::parse(&super::super::clean_url(&env("QBT_URL")).unwrap()).unwrap();
        let client = super::super::client().unwrap();
        let (user, password) = (env("QBT_USER"), env("QBT_PASS"));
        let login = Login {
            client: &client,
            base: &base,
            user: &user,
            password: &password,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        let answer = rt.block_on(run(&login, Ask::Status));
        match answer {
            Ok(Answer::Status(st)) => println!("OK, {} torrents", st.torrents.len()),
            Ok(Answer::Added) => unreachable!(),
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn maindata_is_read() {
        let raw = r#"{"rid":1,"server_state":{"dl_info_speed":10,"up_info_speed":20,"free_space_on_disk":500,"alltime_dl":100,"alltime_ul":250},
            "torrents":{"abc":{"name":"Film","size":1000,"progress":0.5,"dlspeed":3,"upspeed":4,"ratio":1.2,"state":"stalledUP"}}}"#;
        let st = status(serde_json::from_str(raw).unwrap());
        assert_eq!(st.free_bytes, Some(500));
        assert_eq!(st.ratio, Some(2.5));
        assert_eq!(st.torrents[0].state, "partage");
        assert_eq!(st.torrents[0].hash, "abc");
    }
}
