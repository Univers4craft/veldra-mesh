//! Musique : MusicBrainz (albums) et Cover Art Archive (pochettes), puis
//! TheAudioDB (présentation), Deezer (pochette, titres) et iTunes pour ce
//! que MusicBrainz n'a pas, tous sans clé.
//! MusicBrainz demande au plus une requête par seconde.

use serde_json::Value;

use super::chain::Chain;
use super::pace::Pace;
use super::{audiodb, clean, deezer, itunes, similarity, Client, Info};

pub static PACE: Pace = Pace::new(1100);

/// « Artistes » d'une compilation.
const VARIOUS: &[&str] = &[
    "va",
    "various artists",
    "various",
    "artistes divers",
    "compilation",
];

/// Mots d'un nom de torrent qui désignent tout ou partie de l'œuvre d'un
/// artiste plutôt qu'un album : on prend alors la fiche de l'artiste.
const WHOLE_WORK: &[&str] = &[
    "discographie",
    "discography",
    "integrale",
    "intégrale",
    "anthologie",
    "anthology",
    "collection",
    "best of",
    "greatest hits",
    "compilation",
    "albums",
];

const SEARCH: &str = "https://musicbrainz.org/ws/2/release-group/";
const COVER: &str = "https://coverartarchive.org/release-group";

/// « Artiste - Album (2003) FLAC » → album d'un artiste : MusicBrainz,
/// puis Deezer, puis iTunes tant qu'il manque la pochette.
pub async fn lookup(client: &Client, raw: &str) -> anyhow::Result<Vec<Info>> {
    let release = clean(&super::music_name::tidy(raw));
    let (artist, album) = split(&release.title);
    if album.is_empty() {
        return Ok(Vec::new());
    }
    // « VA - NRJ Hits 2026 » : compilation, sans artiste à chercher.
    let artist = artist.filter(|a| !VARIOUS.contains(&a.to_lowercase().as_str()));
    let mut chain = Chain::new(true);
    if let Some(a) = artist.filter(|_| whole_work(album)) {
        chain.add(deezer::lookup(client, Some(a), "").await, true);
        return chain.finish();
    }
    chain.add(musicbrainz(client, artist, album).await, true);
    // Présentation de l'album (souvent en français), puis pochette et
    // liste des titres chez Deezer, puis pochette chez iTunes.
    chain.add(audiodb::lookup(client, artist, album).await, false);
    if !chain.done() && deezer::PACE.open() {
        chain.add(deezer::lookup(client, artist, album).await, false);
    }
    if !chain.has_image() {
        chain.add(itunes::lookup(client, artist, album).await, false);
    }
    chain.finish()
}

fn whole_work(album: &str) -> bool {
    let lower = album.to_lowercase();
    WHOLE_WORK.iter().any(|w| lower.contains(w))
}

async fn musicbrainz(
    client: &Client,
    artist: Option<&str>,
    album: &str,
) -> anyhow::Result<Option<Info>> {
    let query = match artist {
        Some(a) => format!(
            "releasegroup:\"{}\" AND artist:\"{}\"",
            quote(album),
            quote(a)
        ),
        None => format!("releasegroup:\"{}\"", quote(album)),
    };
    PACE.wait().await;
    let json = PACE.record(
        client
            .json(client.http.get(SEARCH).query(&[
                ("query", query.as_str()),
                ("fmt", "json"),
                ("limit", "5"),
            ]))
            .await,
    )?;
    Ok(best(&json, artist, album))
}

fn best(json: &Value, artist: Option<&str>, album: &str) -> Option<Info> {
    json["release-groups"].as_array()?.iter().find_map(|g| {
        let title = g["title"].as_str()?;
        let credit = g["artist-credit"][0]["name"].as_str().unwrap_or_default();
        let artist_ok = artist.map_or(true, |a| similarity(a, credit) >= 0.6);
        if g["score"].as_u64().unwrap_or(0) < 90 || similarity(album, title) < 0.7 || !artist_ok {
            return None;
        }
        let id = g["id"].as_str()?.to_owned();
        let year = g["first-release-date"]
            .as_str()
            .and_then(|d| d.get(..4)?.parse().ok());
        let genres = g["tags"]
            .as_array()
            .map(|t| {
                t.iter()
                    .filter_map(|t| t["name"].as_str().map(str::to_owned))
                    .take(4)
                    .collect()
            })
            .unwrap_or_default();
        Some(Info {
            image_url: Some(format!("{COVER}/{id}/front-250")),
            id: ("musicbrainz", id),
            title: title.to_owned(),
            year,
            genres,
            creator: (!credit.is_empty()).then(|| ("artiste", credit.to_owned())),
            ..Info::default()
        })
    })
}

/// « Artiste - Album » ; sans tiret, tout est l'album.
fn split(title: &str) -> (Option<&str>, &str) {
    match title.split_once(" - ") {
        Some((a, b)) if !a.trim().is_empty() => (Some(a.trim()), b.trim()),
        _ => (None, title.trim()),
    }
}

/// Retire ce qui casserait la requête Lucene de MusicBrainz.
fn quote(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(c, '"' | '\\' | ':' | '(' | ')' | '[' | ']' | '{' | '}'))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_album() {
        let json: Value = serde_json::from_str(
            r#"{"release-groups":[
                {"id":"x1","score":100,"title":"Polaris Tour","first-release-date":"2005",
                 "artist-credit":[{"name":"Emilie Simon"}]},
                {"id":"x2","score":95,"title":"Polaris","first-release-date":"2003-05-12",
                 "artist-credit":[{"name":"Émilie Simon"}],"tags":[{"name":"electronic"}]}
            ]}"#,
        )
        .unwrap();
        let info = best(&json, Some("Emilie Simon"), "Polaris").unwrap();
        assert_eq!(info.id.1, "x2");
        assert_eq!(info.year, Some(2003));
        assert_eq!(info.genres, ["electronic"]);
        assert!(best(&json, Some("Sardou"), "Polaris").is_none());
        assert_eq!(
            split("Robbie Williams - BRITPOP"),
            (Some("Robbie Williams"), "BRITPOP")
        );
        assert_eq!(quote("a\"b:c"), "abc");
        assert!(whole_work("Discographie 1995-2020"));
        assert!(!whole_work("Polaris"));
    }
}
