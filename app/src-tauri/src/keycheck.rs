//! Vérification des clés d'API auprès de leur service. Seule la clé part,
//! vers ce service et lui seul.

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

/// Vrai si TMDB accepte cette clé.
pub async fn tmdb(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    let url = "https://api.themoviedb.org/3/authentication";
    // Jeton de lecture (v4, format JWT) dans un en-tête ; la clé v3
    // n'est acceptée par TMDB qu'en paramètre, encodé par reqwest.
    let request = if value.starts_with("eyJ") {
        client.get(url).bearer_auth(value)
    } else {
        client.get(url).query(&[("api_key", value)])
    };
    let response = request.send().await.map_err(offline)?;
    Ok(response.status().is_success())
}

/// Vrai si Google Books accepte cette clé (une clé refusée donne 400).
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

/// Vrai si OpenSubtitles.com accepte cette clé (une clé refusée donne 401
/// ou 403). La clé part dans l'en-tête prévu, jamais dans l'adresse.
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

/// Vrai si AcoustID accepte cette clé d'application.
pub async fn acoustid(client: &reqwest::Client, value: &str) -> CommandResult<bool> {
    // Clé dans le corps d'un POST, jamais dans l'adresse.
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
    // Code 4 : « invalid API key ». Toute autre réponse prouve que la clé a
    // été acceptée (l'empreinte de test, elle, est factice).
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap_or_default();
    Ok(json["error"]["code"] != 4)
}

/// Vrai si Twitch (IGDB) accepte ce couple identifiant / secret.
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
