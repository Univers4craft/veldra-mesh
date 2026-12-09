//! Musique, en dernier recours : la recherche d'iTunes (sans clé). Apple
//! demande de rester sous 20 requêtes par minute, d'où l'écart de 3,1 s :
//! elle ne sert qu'aux albums que ni MusicBrainz ni Deezer n'ont trouvés.

use serde_json::Value;

use super::deezer::{artist_close, bare_album};
use super::pace::Pace;
use super::{similarity, Client, Info};

const SEARCH: &str = "https://itunes.apple.com/search";
pub static PACE: Pace = Pace::new(3100);

pub async fn lookup(
    client: &Client,
    artist: Option<&str>,
    album: &str,
) -> anyhow::Result<Option<Info>> {
    if album.is_empty() || !PACE.open() {
        return Ok(None);
    }
    let term = match artist {
        Some(a) => format!("{a} {album}"),
        None => album.to_owned(),
    };
    PACE.wait().await;
    let json = PACE.record(
        client
            .json(client.http.get(SEARCH).query(&[
                ("term", term.as_str()),
                ("entity", "album"),
                ("media", "music"),
                ("country", "FR"),
                ("limit", "10"),
            ]))
            .await,
    )?;
    Ok(best(&json, artist, album))
}

fn best(json: &Value, artist: Option<&str>, album: &str) -> Option<Info> {
    json["results"].as_array()?.iter().find_map(|r| {
        let title = r["collectionName"].as_str()?;
        let credit = r["artistName"].as_str().unwrap_or_default();
        if !artist.map_or(true, |a| artist_close(a, credit))
            || similarity(album, &bare_album(title)) < 0.7
        {
            return None;
        }
        Some(Info {
            id: ("itunes", r["collectionId"].as_u64()?.to_string()),
            title: title.to_owned(),
            year: r["releaseDate"]
                .as_str()
                .and_then(|d| d.get(..4)?.parse().ok()),
            genres: r["primaryGenreName"]
                .as_str()
                .map(|g| vec![g.to_owned()])
                .unwrap_or_default(),
            creator: (!credit.is_empty()).then(|| ("artiste", credit.to_owned())),
            // La vignette de 100 px existe aussi en 600 px.
            image_url: r["artworkUrl100"]
                .as_str()
                .map(|u| u.replace("100x100bb", "600x600bb")),
            ..Info::default()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_album() {
        let json: Value = serde_json::from_str(
            r#"{"results":[{"collectionId":5,"collectionName":"Civilisation (Édition Deluxe)",
                "artistName":"Orelsan","releaseDate":"2021-11-19T08:00:00Z",
                "primaryGenreName":"Hip-hop/Rap",
                "artworkUrl100":"https://is1.mzstatic.com/a/100x100bb.jpg"}]}"#,
        )
        .unwrap();
        let info = best(&json, Some("Orelsan"), "Civilisation").unwrap();
        assert_eq!(info.year, Some(2021));
        assert_eq!(
            info.image_url.as_deref(),
            Some("https://is1.mzstatic.com/a/600x600bb.jpg")
        );
        assert!(best(&json, Some("Nekfeu"), "Civilisation").is_none());
    }
}
