//! Sorties d'un mois, demandées à chaque source : TMDB (films en salle),
//! TVmaze (nouvelles séries et nouvelles saisons), IGDB (jeux attendus) et
//! MusicBrainz (albums).

use std::collections::HashSet;
use std::time::Duration;

use serde_json::Value;

use super::dates::date_of;
use super::{ReleaseItem, Want};

/// Films TMDB examinés au plus par mois (une requête par film pour la date du pays).
const TMDB_MOVIES: usize = 40;
const TVMAZE_PAUSE: Duration = Duration::from_millis(400);

pub async fn fetch(want: &Want) -> anyhow::Result<Vec<ReleaseItem>> {
    match want.source {
        "tmdb" => tmdb(want).await,
        "tvmaze" => tvmaze(want).await,
        "igdb" => igdb(want).await,
        "musicbrainz" => musicbrainz(want).await,
        _ => anyhow::bail!("source inconnue"),
    }
}

fn http() -> anyhow::Result<reqwest::Client> {
    Ok(crate::vpn::client()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!(
            "VeldraMesh/",
            env!("CARGO_PKG_VERSION"),
            " (logiciel libre de partage pair a pair)"
        ))
        .build()?)
}

async fn get_json(client: &reqwest::Client, url: &str) -> anyhow::Result<Value> {
    Ok(client
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url())?
        .error_for_status()
        .map_err(|e| e.without_url())?
        .json()
        .await
        .map_err(|e| e.without_url())?)
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().trim().to_owned()
}

/// Films qui sortent en salle ce mois-ci dans le pays, les plus attendus d'abord.
async fn tmdb(want: &Want) -> anyhow::Result<Vec<ReleaseItem>> {
    let tmdb = tokio::task::spawn_blocking(crate::tmdb::Tmdb::from_keychain)
        .await?
        .ok_or_else(|| anyhow::anyhow!("clé TMDB absente"))?;
    let m = want.month;
    let mut movies = Vec::new();
    for page in 1..=2 {
        let json = tmdb
            .get(
                "/discover/movie",
                &format!(
                    "region={c}&language={l}&include_adult=false&sort_by=popularity.desc\
                     &with_release_type=2|3&release_date.gte={from}&release_date.lte={to}&page={page}",
                    c = want.country,
                    l = want.language,
                    from = m.first(),
                    to = m.last(),
                ),
            )
            .await?;
        let results = json["results"].as_array().cloned().unwrap_or_default();
        let done = results.len() < 20;
        movies.extend(results);
        if done {
            break;
        }
    }
    let mut items = Vec::new();
    for movie in movies.iter().take(TMDB_MOVIES) {
        let Some(id) = movie["id"].as_u64() else {
            continue;
        };
        let title = text(&movie["title"]);
        if title.is_empty() {
            continue;
        }
        // La date renvoyée est celle de la première sortie mondiale : on
        // cherche celle du pays.
        let dates = tmdb
            .get(&format!("/movie/{id}/release_dates"), "")
            .await
            .unwrap_or_default();
        let date = local_release(&dates, &want.country)
            .filter(|d| d.starts_with(&m.prefix()))
            .or_else(|| Some(text(&movie["release_date"])).filter(|d| d.starts_with(&m.prefix())));
        if let Some(date) = date {
            items.push(ReleaseItem {
                source: "tmdb",
                kind: "film",
                date,
                title,
                detail: String::new(),
            });
        }
    }
    Ok(items)
}

/// Première sortie en salle (type 2 ou 3) dans le pays, « AAAA-MM-JJ ».
fn local_release(json: &Value, country: &str) -> Option<String> {
    json["results"]
        .as_array()?
        .iter()
        .find(|r| r["iso_3166_1"] == country)?["release_dates"]
        .as_array()?
        .iter()
        .filter(|d| matches!(d["type"].as_u64(), Some(2 | 3)))
        .filter_map(|d| d["release_date"].as_str()?.get(..10).map(str::to_owned))
        .min()
}

/// Premiers épisodes (nouvelle série ou nouvelle saison), à la télé du pays
/// et sur les plateformes, jour par jour.
async fn tvmaze(want: &Want) -> anyhow::Result<Vec<ReleaseItem>> {
    let client = http()?;
    let m = want.month;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    let mut failures = 0;
    for d in 1..=m.days() {
        let day = m.day(d);
        for url in [
            format!(
                "https://api.tvmaze.com/schedule?country={}&date={day}",
                want.country
            ),
            format!("https://api.tvmaze.com/schedule/web?date={day}"),
        ] {
            tokio::time::sleep(TVMAZE_PAUSE).await;
            let Ok(json) = get_json(&client, &url).await else {
                failures += 1;
                continue;
            };
            for ep in json.as_array().into_iter().flatten() {
                if let Some(item) = tvmaze_item(ep, &day) {
                    if seen.insert((item.title.clone(), item.detail.clone())) {
                        items.push(item);
                    }
                }
            }
        }
    }
    if items.is_empty() && failures > 0 {
        anyhow::bail!("TVmaze injoignable");
    }
    Ok(items)
}

fn tvmaze_item(ep: &Value, day: &str) -> Option<ReleaseItem> {
    if ep["number"].as_u64() != Some(1) {
        return None;
    }
    let show = if ep["show"].is_object() {
        &ep["show"]
    } else {
        &ep["_embedded"]["show"]
    };
    let title = text(&show["name"]);
    let season = ep["season"].as_u64()?;
    (!title.is_empty()).then(|| ReleaseItem {
        source: "tvmaze",
        kind: "serie",
        date: day.to_owned(),
        title,
        detail: format!("S{season:02}"),
    })
}

/// Jeux attendus (« hype » IGDB) qui sortent ce mois-ci, plateformes réunies.
async fn igdb(want: &Want) -> anyhow::Result<Vec<ReleaseItem>> {
    let client = crate::meta::Client::new()?;
    let igdb = crate::meta::games::Igdb::from_keychain(&client)
        .await
        .ok_or_else(|| anyhow::anyhow!("clés IGDB absentes"))?;
    let (from, to) = want.month.bounds();
    let json = igdb.release_dates(&client, from, to).await?;
    let mut items: Vec<ReleaseItem> = Vec::new();
    for r in json.as_array().into_iter().flatten() {
        let (Some(secs), title) = (r["date"].as_i64(), text(&r["game"]["name"])) else {
            continue;
        };
        if title.is_empty() {
            continue;
        }
        let date = date_of(secs);
        let platform = text(&r["platform"]["abbreviation"]);
        match items
            .iter_mut()
            .find(|i| i.title == title && i.date == date)
        {
            Some(item) if !platform.is_empty() && !item.detail.contains(&platform) => {
                if !item.detail.is_empty() {
                    item.detail.push_str(", ");
                }
                item.detail.push_str(&platform);
            }
            Some(_) => {}
            None => items.push(ReleaseItem {
                source: "igdb",
                kind: "jeu",
                date,
                title,
                detail: platform,
            }),
        }
    }
    Ok(items)
}

/// Albums officiels sortis dans le pays ce mois-ci.
async fn musicbrainz(want: &Want) -> anyhow::Result<Vec<ReleaseItem>> {
    let client = http()?;
    let m = want.month;
    let query = format!(
        "date:[{} TO {}] AND primarytype:album AND status:official AND country:{}",
        m.first(),
        m.last(),
        want.country
    );
    let mut url = url::Url::parse("https://musicbrainz.org/ws/2/release/")?;
    url.query_pairs_mut()
        .append_pair("query", &query)
        .append_pair("fmt", "json")
        .append_pair("limit", "100");
    let json = get_json(&client, url.as_str()).await?;
    let mut seen = HashSet::new();
    let mut items = Vec::new();
    for r in json["releases"].as_array().into_iter().flatten() {
        let title = text(&r["title"]);
        let date = text(&r["date"]);
        if title.is_empty() || !date.starts_with(&m.prefix()) || date.len() != 10 {
            continue;
        }
        let artist = text(&r["artist-credit"][0]["name"]);
        if seen.insert((title.to_lowercase(), artist.to_lowercase())) {
            items.push(ReleaseItem {
                source: "musicbrainz",
                kind: "musique",
                date,
                title,
                detail: artist,
            });
        }
    }
    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn date_de_sortie_du_pays() {
        let dates = json!({ "results": [
            { "iso_3166_1": "US", "release_dates": [{ "type": 3, "release_date": "2026-12-10T00:00:00.000Z" }] },
            { "iso_3166_1": "FR", "release_dates": [
                { "type": 1, "release_date": "2026-11-02T00:00:00.000Z" },
                { "type": 3, "release_date": "2026-12-16T00:00:00.000Z" }
            ] }
        ] });
        assert_eq!(local_release(&dates, "FR").as_deref(), Some("2026-12-16"));
        assert_eq!(local_release(&dates, "DE"), None);
    }

    #[test]
    fn first_episodes_only() {
        let premiere = json!({ "season": 3, "number": 1, "show": { "name": "Lupin" } });
        let suite = json!({ "season": 3, "number": 2, "show": { "name": "Lupin" } });
        let web =
            json!({ "season": 1, "number": 1, "_embedded": { "show": { "name": "Arcane" } } });
        assert_eq!(tvmaze_item(&premiere, "2026-12-01").unwrap().detail, "S03");
        assert!(tvmaze_item(&suite, "2026-12-01").is_none());
        assert_eq!(tvmaze_item(&web, "2026-12-01").unwrap().title, "Arcane");
    }
}
