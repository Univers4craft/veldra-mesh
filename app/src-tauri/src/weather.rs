//! Weather for the desktop app: Open-Meteo, with no key or account.
//! Only the city typed by the user is sent, nothing is kept.

use serde_json::{json, Value};

use crate::commands::CommandResult;

const GEOCODING: &str = "https://geocoding-api.open-meteo.com/v1/search";
const FORECAST: &str = "https://api.open-meteo.com/v1/forecast";

#[tauri::command]
pub async fn weather(city: String, language: String) -> CommandResult<Value> {
    let city = city.trim();
    if city.is_empty() || city.chars().count() > 80 {
        return Err("Indiquez une ville.".into());
    }
    let lang: String = language
        .chars()
        .take(2)
        .filter(char::is_ascii_alphabetic)
        .collect();
    let client = crate::keycheck::http_client()?;
    let places = get(
        &client,
        GEOCODING,
        &[
            ("name", city),
            ("count", "1"),
            ("language", lang.as_str()),
            ("format", "json"),
        ],
    )
    .await?;
    let place = places["results"]
        .get(0)
        .ok_or_else(|| format!("Ville introuvable : {city}"))?;
    let (lat, lon) = (
        place["latitude"].as_f64().ok_or("Ville introuvable.")?,
        place["longitude"].as_f64().ok_or("Ville introuvable.")?,
    );
    let forecast = get(
        &client,
        FORECAST,
        &[
            ("latitude", lat.to_string().as_str()),
            ("longitude", lon.to_string().as_str()),
            (
                "current",
                "temperature_2m,apparent_temperature,relative_humidity_2m,weather_code,wind_speed_10m,is_day",
            ),
            (
                "daily",
                "weather_code,temperature_2m_max,temperature_2m_min,precipitation_probability_max",
            ),
            ("timezone", "auto"),
            ("forecast_days", "7"),
        ],
    )
    .await?;
    Ok(json!({
        "place": {
            "name": place["name"],
            "region": place["admin1"],
            "country": place["country"],
        },
        "current": forecast["current"],
        "daily": forecast["daily"],
    }))
}

async fn get(client: &reqwest::Client, url: &str, query: &[(&str, &str)]) -> CommandResult<Value> {
    let body = client
        .get(url)
        .query(query)
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| "Service météo injoignable.".to_owned())?
        .bytes()
        .await
        .map_err(|_| "Service météo injoignable.".to_owned())?;
    serde_json::from_slice(&body).map_err(|_| "Réponse météo illisible.".to_owned())
}
