//! Livres : Google Books, très fourni en éditions françaises, avec
//! couverture et résumé de l'éditeur. Répond sans clé (quota partagé plus
//! serré) ; une clé personnelle, facultative, se saisit dans Réglages ›
//! Clés d'API. Elle part en paramètre, comme Google le demande, jamais
//! ailleurs.

use serde_json::Value;
use veldra_core::keychain::Keychain;
use veldra_core::secrets::ApiKey;

use super::books::matches;
use super::pace::Pace;
use super::{Client, Info};

const API: &str = "https://www.googleapis.com/books/v1/volumes";
pub static PACE: Pace = Pace::new(400);

/// Clé de l'utilisateur, lue une fois par passage.
pub async fn key() -> Option<String> {
    tokio::task::spawn_blocking(|| ApiKey::GoogleBooks.get(&Keychain).ok().flatten())
        .await
        .ok()
        .flatten()
}

pub async fn lookup(
    client: &Client,
    key: Option<&str>,
    title: &str,
) -> anyhow::Result<Option<Info>> {
    if title.is_empty() || !PACE.open() {
        return Ok(None);
    }
    let mut query = vec![
        ("q", title),
        ("maxResults", "10"),
        ("printType", "books"),
        (
            "fields",
            "items(id,volumeInfo(title,subtitle,authors,publishedDate,description,categories,imageLinks))",
        ),
    ];
    if let Some(k) = key {
        query.push(("key", k));
    }
    PACE.wait().await;
    let json = PACE.record(client.json(client.http.get(API).query(&query)).await)?;
    Ok(best(&json, title))
}

fn best(json: &Value, title: &str) -> Option<Info> {
    let items = json["items"].as_array()?;
    let candidates = items.iter().filter(|item| {
        let v = &item["volumeInfo"];
        let found = full_title(v);
        matches(title, &found, &authors(v))
            || matches(title, v["title"].as_str().unwrap_or_default(), &authors(v))
    });
    // Parmi les éditions qui conviennent, celle qui a résumé et couverture.
    let rank = |item: &&Value| {
        let v = &item["volumeInfo"];
        u8::from(v["description"].is_string()) + u8::from(v["imageLinks"].is_object())
    };
    let mut best: Option<&Value> = None;
    for item in candidates {
        if best.map_or(true, |b| rank(&item) > rank(&b)) {
            best = Some(item);
        }
    }
    let item = best?;
    let v = &item["volumeInfo"];
    Some(Info {
        id: ("googlebooks", item["id"].as_str()?.to_owned()),
        title: v["title"].as_str()?.to_owned(),
        overview: v["description"].as_str().unwrap_or_default().to_owned(),
        year: v["publishedDate"]
            .as_str()
            .and_then(|d| d.get(..4)?.parse().ok()),
        genres: v["categories"]
            .as_array()
            .map(|c| {
                c.iter()
                    .filter_map(|x| x.as_str().map(str::to_owned))
                    .take(4)
                    .collect()
            })
            .unwrap_or_default(),
        creator: authors(v).first().map(|a| ("auteur", (*a).to_owned())),
        image_url: cover(&v["imageLinks"]),
    })
}

fn full_title(v: &Value) -> String {
    let title = v["title"].as_str().unwrap_or_default();
    match v["subtitle"].as_str() {
        Some(sub) => format!("{title} {sub}"),
        None => title.to_owned(),
    }
}

fn authors(v: &Value) -> Vec<&str> {
    v["authors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// Couverture en https, sans le coin corné ajouté par Google.
fn cover(links: &Value) -> Option<String> {
    let url = links["thumbnail"]
        .as_str()
        .or_else(|| links["smallThumbnail"].as_str())?;
    Some(
        url.replacen("http://", "https://", 1)
            .replace("&edge=curl", ""),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_complete_edition() {
        let json: Value = serde_json::from_str(
            r#"{"items":[
                {"id":"a","volumeInfo":{"title":"Psychopompe","authors":["Amélie Nothomb"]}},
                {"id":"b","volumeInfo":{"title":"Psychopompe","authors":["Amélie Nothomb"],
                 "publishedDate":"2023-08-16","description":"<p>Récit</p>","categories":["Fiction"],
                 "imageLinks":{"thumbnail":"http://books.google.com/books/content?id=b&zoom=1&edge=curl"}}},
                {"id":"c","volumeInfo":{"title":"Autre chose","description":"x"}}
            ]}"#,
        )
        .unwrap();
        let info = best(&json, "Psychopompe - Amélie Nothomb").unwrap();
        assert_eq!(info.id.1, "b");
        assert_eq!(info.year, Some(2023));
        assert_eq!(info.creator, Some(("auteur", "Amélie Nothomb".into())));
        assert_eq!(
            info.image_url.as_deref(),
            Some("https://books.google.com/books/content?id=b&zoom=1")
        );
        assert!(best(&json, "Les Misérables").is_none());
    }
}
