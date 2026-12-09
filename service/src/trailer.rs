//! « Voir la bande-annonce » : l'adresse YouTube de la bande-annonce d'un
//! film ou d'une série. Quand l'œuvre est reconnue par TMDB, c'est la vidéo
//! qu'il indique ; sinon, une recherche YouTube sur le titre et l'année.

use std::time::Duration;

use serde_json::Value;
use veldra_core::listing::{Category, ListingBody};

use crate::tmdb::Tmdb;

const WATCH: &str = "https://www.youtube.com/watch?v=";
const SEARCH: &str = "https://www.youtube.com/results";
const WAIT: Duration = Duration::from_secs(8);

/// Adresse à ouvrir pour la fiche, dans la langue `lang` (« fr », « en »…).
pub async fn url(body: &ListingBody, lang: &str) -> String {
    if let Some(found) = from_tmdb(body, lang).await {
        return found;
    }
    search_url(body, lang)
}

async fn from_tmdb(body: &ListingBody, lang: &str) -> Option<String> {
    let id: u64 = body.external_ids.get("tmdb")?.parse().ok()?;
    let kind = match body.category {
        Category::Film => "movie",
        Category::Series => "tv",
        _ => return None,
    };
    let tmdb = tokio::task::spawn_blocking(Tmdb::from_keychain)
        .await
        .ok()??;
    let query = format!("language={lang}&include_video_language={lang},en,null");
    let videos = tokio::time::timeout(WAIT, tmdb.get(&format!("/{kind}/{id}/videos"), &query))
        .await
        .ok()?
        .ok()?;
    best_video(&videos, lang).map(|key| format!("{WATCH}{key}"))
}

/// La meilleure vidéo YouTube : bande-annonce officielle dans la langue
/// voulue d'abord, puis en anglais, puis un teaser.
fn best_video(videos: &Value, lang: &str) -> Option<String> {
    let list = videos["results"].as_array()?;
    list.iter()
        .filter(|v| v["site"] == "YouTube")
        .filter_map(|v| {
            let key = v["key"].as_str()?;
            if key.is_empty()
                || !key
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return None;
            }
            let mut score = match v["type"].as_str()? {
                "Trailer" => 100,
                "Teaser" => 50,
                _ => return None,
            };
            score += match v["iso_639_1"].as_str() {
                Some(l) if l == lang => 40,
                Some("en") => 20,
                _ => 0,
            };
            if v["official"] == true {
                score += 10;
            }
            Some((score, key.to_owned()))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, key)| key)
}

fn search_url(body: &ListingBody, lang: &str) -> String {
    let word = if lang == "fr" {
        "bande annonce"
    } else {
        "trailer"
    };
    let mut terms = body.title.clone();
    if let Some(year) = body.year {
        terms.push_str(&format!(" {year}"));
    }
    terms.push(' ');
    terms.push_str(word);
    let mut url = url::Url::parse(SEARCH).expect("adresse valide");
    url.query_pairs_mut().append_pair("search_query", &terms);
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn picks_the_trailer_in_the_language() {
        let videos = json!({ "results": [
            { "site": "YouTube", "key": "teaserFR", "type": "Teaser", "iso_639_1": "fr", "official": true },
            { "site": "YouTube", "key": "trailerEN", "type": "Trailer", "iso_639_1": "en", "official": true },
            { "site": "YouTube", "key": "trailerFR", "type": "Trailer", "iso_639_1": "fr", "official": false },
            { "site": "Vimeo", "key": "autre", "type": "Trailer", "iso_639_1": "fr" },
            { "site": "YouTube", "key": "making", "type": "Featurette", "iso_639_1": "fr" },
        ]});
        assert_eq!(best_video(&videos, "fr").as_deref(), Some("trailerFR"));
        assert_eq!(best_video(&videos, "en").as_deref(), Some("trailerEN"));
        assert_eq!(best_video(&json!({ "results": [] }), "fr"), None);
    }

    #[test]
    fn search_on_the_title() {
        let body: ListingBody = serde_json::from_value(json!({
            "version": 1, "category": "film", "title": "M3GAN 2.0", "year": 2025,
            "size_bytes": 1, "licence": "", "publisher": "", "publisher_name": "", "published_at": 0,
        }))
        .unwrap();
        assert_eq!(
            search_url(&body, "fr"),
            "https://www.youtube.com/results?search_query=M3GAN+2.0+2025+bande+annonce"
        );
    }
}
