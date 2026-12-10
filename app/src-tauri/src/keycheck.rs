//! Verification of API keys with their service. Only the key leaves,
//! to that service and to it alone.

use crate::commands::CommandResult;

const OFFLINE: &str = "Service injoignable : vérifiez votre connexion.";

fn offline<E>(_: E) -> String {
    OFFLINE.to_owned()
}

pub fn http_client() -> CommandResult<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

/// True if TMDB accepts this key.
pub async fn tmdb(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    let url = "https://api.themoviedb.org/3/authentication";
    // Read token (v4, JWT format) in a header; the v3 key
    // is accepted by TMDB only as a parameter, encoded by reqwest.
    let request = if value.starts_with("eyJ") {
        client.get(url).bearer_auth(value)
    } else {
        client.get(url).query(&[("api_key", value)])
    };
    let response = request.send().await.map_err(offline)?;
    Ok(response.status().is_success())
}

/// True if Google Books accepts this key (a rejected key gives 400).
pub async fn google_books(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    let status = client
        .get("https://www.googleapis.com/books/v1/volumes")
        .query(&[
            ("q", "isbn:9782070612758"),
            ("maxResults", "1"),
            ("key", value),
        ])
        .send()
        .await
        .map_err(offline)?
        .status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("Google Books est saturé pour l'instant : réessayez plus tard.".into());
    }
    Ok(status.is_success())
}

/// True if OpenSubtitles.com accepts this key (a rejected key gives 401
/// or 403). The key goes in the intended header, never in the address.
pub async fn opensubtitles(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    let status = client
        .get("https://api.opensubtitles.com/api/v1/infos/formats")
        .header("Api-Key", value)
        .send()
        .await
        .map_err(offline)?
        .status();
    if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
        return Err("OpenSubtitles est saturé pour l'instant : réessayez plus tard.".into());
    }
    Ok(status.is_success())
}

/// True if AcoustID accepts this application key.
pub async fn acoustid(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    // Key in the body of a POST, never in the address.
    let body = client
        .post("https://api.acoustid.org/v2/lookup")
        .form(&[
            ("client", value),
            ("duration", "1"),
            ("fingerprint", "AQAA"),
        ])
        .send()
        .await
        .map_err(offline)?
        .bytes()
        .await
        .map_err(offline)?;
    // Code 4: "invalid API key". Any other answer proves the key was
    // accepted (the test fingerprint is fake).
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    Ok(json["error"]["code"] != 4)
}

/// True if Twitch (IGDB) accepts this identifier / secret pair.
pub async fn twitch(client: &reqwest::Client, id: &str, secret: &str) -> CommandResult<bool> {
    let status = client
        .post("https://id.twitch.tv/oauth2/token")
        .form(&[
            ("client_id", id),
            ("client_secret", secret),
            ("grant_type", "client_credentials"),
        ])
        .send()
        .await
        .map_err(offline)?
        .status();
    Ok(status.is_success())
}
