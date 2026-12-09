//! Musique : TheAudioDB, pour le texte de présentation d'un album (souvent
//! en français) et sa pochette. On utilise la clé publique de test que
//! TheAudioDB publie pour les petits projets libres (« 123 ») : ce n'est
//! pas un secret. Elle est limitée à 30 requêtes par minute.

use serde_json::Value;

use super::deezer::{artist_close, bare_album};
use super::pace::Pace;
use super::{similarity, Client, Info};

const SEARCH: &str = "https://www.theaudiodb.com/api/v1/json/123/searchalbum.php";
pub static PACE: Pace = Pace::new(2100);

/// Il faut l'artiste : TheAudioDB ne cherche pas un album seul.
pub async fn lookup(
    client: &Client,
    artist: Option<&str>,
    album: &str,
) -> anyhow::Result<Option<Info>> {
    let Some(artist) = artist else {
        return Ok(None);
    };
    if album.is_empty() || !PACE.open() {
        return Ok(None);
    }
    PACE.wait().await;
    let json = PACE.record(
        client
            .json(
                client
                    .http
                    .get(SEARCH)
                    .query(&[("s", artist), ("a", album)]),
            )
            .await,
    )?;
    Ok(best(&json, artist, album))
}

fn best(json: &Value, artist: &str, album: &str) -> Option<Info> {
    json["album"].as_array()?.iter().find_map(|a| {
        let title = a["strAlbum"].as_str()?;
        let credit = a["strArtist"].as_str().unwrap_or_default();
        if !artist_close(artist, credit) || similarity(album, &bare_album(title)) < 0.7 {
            return None;
        }
        let overview = ["strDescriptionFR", "strDescriptionEN", "strDescription"]
            .iter()
            .find_map(|k| a[*k].as_str().filter(|t| !t.trim().is_empty()))
            .unwrap_or_default();
        Some(Info {
            id: ("audiodb", a["idAlbum"].as_str()?.to_owned()),
            title: title.to_owned(),
            overview: overview.to_owned(),
            year: a["intYearReleased"].as_str().and_then(|y| y.parse().ok()),
            genres: a["strGenre"]
                .as_str()
                .filter(|g| !g.is_empty())
                .map(|g| vec![g.to_owned()])
                .unwrap_or_default(),
            creator: Some(("artiste", credit.to_owned())),
            image_url: a["strAlbumThumb"]
                .as_str()
                .filter(|u| u.starts_with("https://"))
                .map(str::to_owned),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_in_french() {
        let json: Value = serde_json::from_str(
            r#"{"album":[{"idAlbum":"2374909","strAlbum":"Civilisation","strArtist":"OrelSan",
                "intYearReleased":"2021","strGenre":"Hip-Hop","strDescriptionEN":null,
                "strDescriptionFR":"Civilisation est le quatrième album studio d'Orelsan.",
                "strAlbumThumb":"https://r2.theaudiodb.com/x.jpg"}]}"#,
        )
        .unwrap();
        let info = best(&json, "Orelsan", "Civilisation").unwrap();
        assert!(info.overview.starts_with("Civilisation est"));
        assert_eq!(info.year, Some(2021));
        assert!(best(&json, "Nekfeu", "Civilisation").is_none());
        assert!(best(&serde_json::json!({ "album": null }), "Orelsan", "x").is_none());
    }
}
