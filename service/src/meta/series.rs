//! Séries et animés que TMDB n'a pas trouvés : TVmaze, puis AniList pour
//! les animés (tous deux sans clé).

use serde_json::{json, Value};

use super::{clean, similarity, Client, Info};

const TVMAZE: &str = "https://api.tvmaze.com/search/shows";
const ANILIST: &str = "https://graphql.anilist.co";
const ANILIST_QUERY: &str = "query($s:String){Page(perPage:5){media(search:$s){id format \
    title{romaji english native} startDate{year} description(asHtml:false) genres \
    coverImage{large}}}}";

pub async fn lookup(client: &Client, raw: &str) -> anyhow::Result<Option<Info>> {
    let release = clean(raw);
    let title = release.title;
    if title.is_empty() {
        return Ok(None);
    }
    let shows = client
        .json(client.http.get(TVMAZE).query(&[("q", title.as_str())]))
        .await?;
    if let Some(info) = best_tvmaze(&shows, &title) {
        return Ok(Some(info));
    }
    let anime = client
        .json(
            client
                .http
                .post(ANILIST)
                .json(&json!({ "query": ANILIST_QUERY, "variables": { "s": title } })),
        )
        .await?;
    Ok(best_anilist(&anime, &title))
}

fn best_tvmaze(json: &Value, title: &str) -> Option<Info> {
    json.as_array()?.iter().find_map(|r| {
        let show = &r["show"];
        let name = show["name"].as_str()?;
        if similarity(title, name) < 0.8 {
            return None;
        }
        Some(Info {
            id: ("tvmaze", show["id"].as_u64()?.to_string()),
            title: name.to_owned(),
            overview: show["summary"].as_str().unwrap_or_default().to_owned(),
            year: show["premiered"]
                .as_str()
                .and_then(|d| d.get(..4)?.parse().ok()),
            genres: strings(&show["genres"]),
            image_url: show["image"]["medium"].as_str().map(str::to_owned),
            ..Info::default()
        })
    })
}

fn best_anilist(json: &Value, title: &str) -> Option<Info> {
    json["data"]["Page"]["media"]
        .as_array()?
        .iter()
        .find_map(|m| {
            let names =
                ["english", "romaji", "native"].map(|k| m["title"][k].as_str().unwrap_or_default());
            let name = names
                .iter()
                .copied()
                .find(|n| similarity(title, n) >= 0.8)?;
            Some(Info {
                id: ("anilist", m["id"].as_u64()?.to_string()),
                title: name.to_owned(),
                overview: m["description"].as_str().unwrap_or_default().to_owned(),
                year: m["startDate"]["year"]
                    .as_u64()
                    .and_then(|y| u16::try_from(y).ok()),
                genres: strings(&m["genres"]),
                image_url: m["coverImage"]["large"].as_str().map(str::to_owned),
                ..Info::default()
            })
        })
}

fn strings(v: &Value) -> Vec<String> {
    v.as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .take(4)
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_series_and_animes() {
        let tv: Value = serde_json::from_str(
            r#"[{"score":0.7,"show":{"id":1,"name":"Prison Break","premiered":"2005-08-29"}},
                {"score":0.9,"show":{"id":2,"name":"Prison School","premiered":"2015-07-11",
                 "genres":["Comedy"],"summary":"<p>Lycée</p>",
                 "image":{"medium":"https://static.tvmaze.com/a.jpg"}}}]"#,
        )
        .unwrap();
        let info = best_tvmaze(&tv, "Prison School").unwrap();
        assert_eq!(info.id, ("tvmaze", "2".into()));
        assert_eq!(info.year, Some(2015));
        let anime: Value = serde_json::from_str(
            r#"{"data":{"Page":{"media":[{"id":20807,"title":{"romaji":"Kangoku Gakuen",
                "english":"Prison School"},"startDate":{"year":2015},"genres":["Comedy"],
                "coverImage":{"large":"https://s4.anilist.co/x.jpg"}}]}}}"#,
        )
        .unwrap();
        assert_eq!(best_anilist(&anime, "Prison School").unwrap().id.1, "20807");
        assert!(best_anilist(&anime, "Naruto").is_none());
    }
}
