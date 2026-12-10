//! "Create my key": a browsing window on the service's website
//! (TMDB, AcoustID, Twitch for IGDB), where the user logs in or creates
//! their account, then requests their API key.
//!
//! A banner in the application's colors guides them. It spots the key as soon
//! as the page displays it (otherwise, the user pastes it into the banner) and
//! offers to add it to the software. The click leads to a fictitious address
//! that the window intercepts; the key is verified with the service before
//! going into the keychain.
//!
//! The window has no access to any application command (it is not
//! in the rights of `capabilities/default.json`).

use std::collections::BTreeMap;
use std::sync::Arc;

use tauri::{AppHandle, Emitter, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use veldra_core::secrets::ApiKey;

use crate::commands::{blocking, CommandResult};
use crate::keycheck;
use crate::state::AppState;

/// Fictitious address (the `.invalid` domain never exists): the keys are
/// in the fragment, which never leaves the machine.
const HANDOFF_HOST: &str = "veldra-mesh.invalid";
const SCRIPT: &str = include_str!("keyhelper/banner.js");
const STYLE: &str = include_str!("keyhelper/banner.css");
/// Banner texts, provided by the interface in its language.
const TEXTS: [&str; 9] = [
    "brand", "login", "goto", "request", "found", "add", "refused", "paste", "secret",
];

/// A service and the keys its page gives.
struct Provider {
    id: &'static str,
    start: &'static str,
    /// Page where the key is displayed (the "Go to the key page" button).
    key_page: &'static str,
    /// Domain of the site (subdomains included).
    site: &'static str,
    keys: &'static [ApiKey],
}

const PROVIDERS: [Provider; 3] = [
    Provider {
        id: "tmdb",
        start: "https://www.themoviedb.org/settings/api",
        key_page: "https://www.themoviedb.org/settings/api",
        site: "themoviedb.org",
        keys: &[ApiKey::Tmdb],
    },
    Provider {
        id: "acoustid",
        start: "https://acoustid.org/new-application",
        key_page: "https://acoustid.org/my-applications",
        site: "acoustid.org",
        keys: &[ApiKey::AcoustId],
    },
    Provider {
        id: "igdb",
        start: "https://dev.twitch.tv/console/apps",
        key_page: "https://dev.twitch.tv/console/apps",
        site: "twitch.tv",
        keys: &[ApiKey::IgdbClientId, ApiKey::IgdbClientSecret],
    },
];

fn provider(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|p| p.id == id)
}

fn label(p: &Provider) -> String {
    format!("cle-{}", p.id)
}

#[tauri::command]
pub async fn key_helper_open(
    provider: String,
    texts: BTreeMap<String, String>,
    app: AppHandle,
) -> CommandResult<()> {
    let p = self::provider(&provider).ok_or("Service inconnu.")?;
    if let Some(window) = app.get_webview_window(&label(p)) {
        return window.set_focus().map_err(|e| e.to_string());
    }
    let texts: BTreeMap<&str, String> = TEXTS
        .iter()
        .map(|k| {
            let v = texts.get(*k).map(|v| v.chars().take(200).collect());
            (*k, v.unwrap_or_default())
        })
        .collect();
    let keys: Vec<&str> = p.keys.iter().map(|k| k.id()).collect();
    let init = format!(
        "window.VELDRA = {{ provider: {}, site: {}, keyPage: {}, keys: {}, style: {}, texts: {}, handoff: {} }};\n{SCRIPT}",
        js(&p.id)?,
        js(&p.site)?,
        js(&p.key_page)?,
        js(&keys)?,
        js(&STYLE)?,
        js(&texts)?,
        js(&format!("https://{HANDOFF_HOST}/cle#"))?,
    );
    let handle = app.clone();
    let url = Url::parse(p.start).map_err(|e| e.to_string())?;
    WebviewWindowBuilder::new(&app, label(p), WebviewUrl::External(url))
        .title(texts["brand"].as_str())
        .inner_size(1100.0, 780.0)
        .initialization_script(&init)
        .on_navigation(move |url| {
            if url.host_str() == Some(HANDOFF_HOST) {
                // "tmdb=..." or "igdb_client_id=...&igdb_client_secret=...";
                // the keys only have letters, digits, "-", "_" and ".".
                let values: BTreeMap<String, String> = url
                    .fragment()
                    .unwrap_or_default()
                    .split('&')
                    .filter_map(|pair| pair.split_once('='))
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect();
                let app = handle.clone();
                tauri::async_runtime::spawn(async move { receive(app, p, values).await });
                return false;
            }
            matches!(url.scheme(), "https" | "about")
        })
        .build()
        .map_err(|e| e.to_string())?;
    Ok(())
}

fn js<T: serde::Serialize + ?Sized>(value: &T) -> CommandResult<String> {
    serde_json::to_string(value).map_err(|e| e.to_string())
}

/// Keys received from the banner: verified, saved, then the window closes.
async fn receive(app: AppHandle, p: &'static Provider, values: BTreeMap<String, String>) {
    let found: Option<Vec<(ApiKey, String)>> = p
        .keys
        .iter()
        .map(|k| {
            let v = values.get(k.id())?.trim().to_owned();
            plausible(*k, &v).then_some((*k, v))
        })
        .collect();
    let saved = match found {
        Some(found) => save(&app, found).await.unwrap_or(false),
        None => false,
    };
    let Some(window) = app.get_webview_window(&label(p)) else {
        return;
    };
    if saved {
        let _ = app.emit_to("main", "api-key-added", p.id);
        let _ = window.close();
    } else {
        let _ = window.eval("window.veldraKeyRefused && window.veldraKeyRefused()");
    }
}

async fn save(app: &AppHandle, found: Vec<(ApiKey, String)>) -> CommandResult<bool> {
    let client = keycheck::http_client()?;
    let value = |k: ApiKey| {
        found
            .iter()
            .find(|(f, _)| *f == k)
            .map(|(_, v)| v.as_str())
            .unwrap_or_default()
    };
    let accepted = match found[0].0 {
        ApiKey::Tmdb => keycheck::tmdb(&client, value(ApiKey::Tmdb)).await?,
        ApiKey::AcoustId => keycheck::acoustid(&client, value(ApiKey::AcoustId)).await?,
        ApiKey::GoogleBooks => keycheck::google_books(&client, value(ApiKey::GoogleBooks)).await?,
        ApiKey::OpenSubtitles => {
            keycheck::opensubtitles(&client, value(ApiKey::OpenSubtitles)).await?
        }
        ApiKey::IgdbClientId | ApiKey::IgdbClientSecret => {
            let (id, secret) = (value(ApiKey::IgdbClientId), value(ApiKey::IgdbClientSecret));
            keycheck::twitch(&client, id, secret).await?
        }
    };
    if !accepted {
        return Ok(false);
    }
    let secrets = Arc::clone(&app.state::<AppState>().secrets);
    blocking(move || {
        for (k, v) in &found {
            k.set(secrets.as_ref(), v).map_err(|e| e.to_string())?;
        }
        Ok(())
    })
    .await?;
    Ok(true)
}

/// Expected format of each key (the service then verifies it).
fn plausible(key: ApiKey, v: &str) -> bool {
    let token = |min: usize, max: usize| {
        (min..=max).contains(&v.len()) && v.bytes().all(|b| b.is_ascii_alphanumeric())
    };
    match key {
        ApiKey::Tmdb => {
            let v3 = v.len() == 32 && v.bytes().all(|b| b.is_ascii_hexdigit());
            let v4 = v.starts_with("eyJ")
                && v.len() <= 512
                && v.split('.').count() == 3
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
            v3 || v4
        }
        ApiKey::AcoustId => token(6, 40),
        // Google API key: "AIza" then 35 characters.
        ApiKey::GoogleBooks => {
            v.len() == 39
                && v.starts_with("AIza")
                && v.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b))
        }
        ApiKey::IgdbClientId | ApiKey::IgdbClientSecret => token(20, 64),
        ApiKey::OpenSubtitles => token(16, 64),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_key_formats() {
        assert!(plausible(ApiKey::Tmdb, "0123456789abcdef0123456789abcdef"));
        assert!(plausible(
            ApiKey::Tmdb,
            "eyJhbGciOiJIUzI1NiJ9.eyJhdWQiOiJ4In0.abc-_"
        ));
        assert!(!plausible(ApiKey::Tmdb, "0123456789abcdef"));
        assert!(!plausible(ApiKey::Tmdb, "eyJ<script>.a.b"));
        assert!(plausible(ApiKey::AcoustId, "Ab12Cd34Ef"));
        assert!(!plausible(ApiKey::AcoustId, "ab cd"));
        assert!(plausible(
            ApiKey::IgdbClientId,
            "abcdefghijklmnopqrstuvwxyz0123"
        ));
        assert!(!plausible(ApiKey::IgdbClientSecret, ""));
    }
}
