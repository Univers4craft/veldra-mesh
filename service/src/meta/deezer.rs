//! Musique : Deezer (sans clé), très complet pour la musique française et
//! les sorties récentes que MusicBrainz n'a pas. Deezer accepte 50
//! requêtes par 5 secondes ; on en reste loin. Pour une discographie ou un
//! nom d'artiste seul, c'est la fiche de l'artiste (photo) qui est prise.

use serde_json::Value;

use super::pace::Pace;
use super::{similarity, Client, Info};

const API: &str = "https://api.deezer.com";
pub static PACE: Pace = Pace::new(200);

/// Album d'un artiste, ou l'artiste seul quand `album` est vide.
pub async fn lookup(
    client: &Client,
    artist: Option<&str>,
    album: &str,
) -> anyhow::Result<Option<Info>> {
    if album.is_empty() {
        return match artist {
            Some(a) => artist_lookup(client, a).await,
            None => Ok(None),
        };
    }
    // La recherche avancée (artist:"…" album:"…") ne trouve souvent rien :
    // la recherche simple, vérifiée ensuite, est bien plus sûre.
    let q = match artist {
        Some(a) => format!("{} {}", quote(a), quote(album)),
        None => quote(album),
    };
    let json = get(
        client,
        "/search/album",
        &[("q", q.as_str()), ("limit", "10")],
    )
    .await?;
    let Some(mut info) = best_album(&json, artist, album) else {
        return Ok(None);
    };
    // Année et genres sont sur la page de l'album.
    if let Ok(full) = get(client, &format!("/album/{}", info.id.1), &[]).await {
        info.year = full["release_date"]
            .as_str()
            .and_then(|d| d.get(..4)?.parse().ok());
        info.overview = tracklist(&full);
        info.genres = full["genres"]["data"]
            .as_array()
            .map(|g| {
                g.iter()
                    .filter_map(|x| x["name"].as_str().map(str::to_owned))
                    .take(4)
                    .collect()
            })
            .unwrap_or_default();
    }
    Ok(Some(info))
}

/// « 1. Titre · 2. Titre… » : la liste des titres sert de résumé à un
/// album (Deezer n'a pas de texte de présentation).
fn tracklist(album: &Value) -> String {
    album["tracks"]["data"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| t["title"].as_str())
        .enumerate()
        .map(|(i, t)| format!("{}. {t}", i + 1))
        .collect::<Vec<_>>()
        .join(" · ")
}

async fn artist_lookup(client: &Client, artist: &str) -> anyhow::Result<Option<Info>> {
    let json = get(client, "/search/artist", &[("q", artist), ("limit", "5")]).await?;
    Ok(best_artist(&json, artist))
}

async fn get(client: &Client, path: &str, query: &[(&str, &str)]) -> anyhow::Result<Value> {
    PACE.wait().await;
    let result = client
        .json(client.http.get(format!("{API}{path}")).query(query))
        .await
        .and_then(|json| {
            // Quota dépassé : Deezer répond 200 avec une erreur dans le corps.
            match json["error"]["code"].as_u64() {
                Some(4) => anyhow::bail!("Deezer : trop de requêtes"),
                Some(800) | None => Ok(json),
                Some(code) => anyhow::bail!("Deezer : erreur {code}"),
            }
        });
    PACE.record(result)
}

fn best_album(json: &Value, artist: Option<&str>, album: &str) -> Option<Info> {
    json["data"].as_array()?.iter().find_map(|a| {
        let title = a["title"].as_str()?;
        let credit = a["artist"]["name"].as_str().unwrap_or_default();
        let bare = bare_album(title);
        let ok = match artist {
            Some(x) => artist_close(x, credit) && similarity(album, &bare) >= 0.7,
            // Sans tiret, le nom peut être « Orelsan Civilisation ».
            None => {
                similarity(album, &bare) >= 0.85
                    || similarity(album, &format!("{credit} {bare}")) >= 0.8
            }
        };
        if !ok {
            return None;
        }
        Some(Info {
            id: ("deezer", a["id"].as_u64()?.to_string()),
            title: title.to_owned(),
            creator: (!credit.is_empty()).then(|| ("artiste", credit.to_owned())),
            image_url: a["cover_xl"]
                .as_str()
                .or_else(|| a["cover_big"].as_str())
                .map(str::to_owned),
            ..Info::default()
        })
    })
}

fn best_artist(json: &Value, artist: &str) -> Option<Info> {
    json["data"].as_array()?.iter().find_map(|a| {
        let name = a["name"].as_str()?;
        if similarity(artist, name) < 0.9 {
            return None;
        }
        Some(Info {
            id: ("deezer-artiste", a["id"].as_u64()?.to_string()),
            title: name.to_owned(),
            creator: Some(("artiste", name.to_owned())),
            image_url: a["picture_xl"]
                .as_str()
                .or_else(|| a["picture_big"].as_str())
                .map(str::to_owned),
            ..Info::default()
        })
    })
}

/// « Feat. », « & » et l'ordre des noms varient d'une base à l'autre.
pub fn artist_close(wanted: &str, credit: &str) -> bool {
    let first = |s: &str| {
        let lower = s.to_lowercase();
        let cut = [" feat", " ft.", " & ", ", ", " x ", " et "]
            .iter()
            .filter_map(|sep| lower.find(sep))
            .min()
            .unwrap_or(lower.len());
        lower[..cut].trim().to_owned()
    };
    similarity(wanted, credit) >= 0.6 || similarity(&first(wanted), &first(credit)) >= 0.8
}

/// « Polaris (Deluxe Edition) » → « Polaris » pour comparer.
pub fn bare_album(title: &str) -> String {
    let lower = title.to_lowercase();
    for mark in [" (", " [", " - "] {
        if let Some(i) = lower.find(mark) {
            let tail = &lower[i..];
            if [
                "deluxe",
                "edition",
                "édition",
                "remaster",
                "expanded",
                "version",
                "bonus",
                "anniversary",
                "live",
                "explicit",
                "collector",
            ]
            .iter()
            .any(|w| tail.contains(w))
            {
                return title[..i].trim().to_owned();
            }
        }
    }
    title.to_owned()
}

fn quote(s: &str) -> String {
    s.chars().filter(|c| !matches!(c, '"' | '\\')).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_album_and_the_artist() {
        let json: Value = serde_json::from_str(
            r#"{"data":[
                {"id":1,"title":"Polaris Tour","artist":{"name":"Emilie Simon"}},
                {"id":2,"title":"Polaris (Deluxe Edition)","artist":{"name":"Émilie Simon"},
                 "cover_xl":"https://e-cdns-images.dzcdn.net/x/1000x1000.jpg"}
            ]}"#,
        )
        .unwrap();
        let info = best_album(&json, Some("Emilie Simon"), "Polaris").unwrap();
        assert_eq!(info.id, ("deezer", "2".into()));
        assert!(info.image_url.unwrap().ends_with("1000x1000.jpg"));
        assert!(best_album(&json, Some("Sardou"), "Polaris").is_none());
        assert_eq!(
            best_album(&json, None, "Emilie Simon Polaris")
                .unwrap()
                .id
                .1,
            "2"
        );

        let artists: Value = serde_json::from_str(
            r#"{"data":[{"id":9,"name":"Jul","picture_xl":"https://x/p.jpg"}]}"#,
        )
        .unwrap();
        assert_eq!(best_artist(&artists, "JUL").unwrap().id.1, "9");
        assert!(best_artist(&artists, "Julien Doré").is_none());
        assert!(artist_close("Ninho", "Ninho, Jul"));
        let full: Value = serde_json::from_str(
            r#"{"tracks":{"data":[{"title":"Shonen"},{"title":"L'odeur de l'essence"}]}}"#,
        )
        .unwrap();
        assert_eq!(tracklist(&full), "1. Shonen · 2. L'odeur de l'essence");
        assert!(artist_close("Orelsan feat Stromae", "Orelsan"));
    }
}
