//! What the requests ask of TMDB: search for a work to request.

use serde::Serialize;

use crate::import::text::encode;
use crate::tmdb::Tmdb;

/// Search results shown at most.
const MAX_RESULTS: usize = 8;

/// A work found, to request.
#[derive(Debug, Serialize)]
pub struct Candidate {
    pub kind: String,
    pub tmdb: u64,
    pub title: String,
    pub year: Option<u16>,
    pub overview: String,
    pub poster_path: Option<String>,
    pub poster_hex: Option<String>,
}

/// Movies and series whose title matches, with their small poster.
pub async fn search(tmdb: &Tmdb, query: &str) -> anyhow::Result<Vec<Candidate>> {
    let q = format!(
        "query={}&language=fr-FR&include_adult=false",
        encode(query.trim())
    );
    let results = tmdb.get("/search/multi", &q).await?;
    let mut list: Vec<Candidate> = results["results"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|r| {
            let kind = r["media_type"].as_str()?;
            if !matches!(kind, "movie" | "tv") {
                return None;
            }
            let title = r["title"]
                .as_str()
                .or(r["name"].as_str())?
                .trim()
                .to_owned();
            let date = r["release_date"].as_str().or(r["first_air_date"].as_str());
            Some(Candidate {
                kind: kind.to_owned(),
                tmdb: r["id"].as_u64().filter(|id| *id > 0)?,
                title,
                year: date.and_then(|d| d.get(..4)?.parse().ok()),
                overview: r["overview"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(300)
                    .collect(),
                poster_path: r["poster_path"].as_str().map(str::to_owned),
                poster_hex: None,
            })
        })
        .take(MAX_RESULTS)
        .collect();
    for c in &mut list {
        if let Some(path) = &c.poster_path {
            c.poster_hex = tmdb.thumbnail(path).await.map(hex::encode);
        }
    }
    Ok(list)
}

/// Title, year and small poster of a work, to sign the request.
pub async fn work(tmdb: &Tmdb, kind: &str, id: u64) -> anyhow::Result<Candidate> {
    anyhow::ensure!(matches!(kind, "movie" | "tv") && id > 0, "œuvre inconnue");
    let d = tmdb.get(&format!("/{kind}/{id}"), "language=fr-FR").await?;
    let title = d["title"]
        .as_str()
        .or(d["name"].as_str())
        .unwrap_or_default()
        .trim()
        .to_owned();
    anyhow::ensure!(!title.is_empty(), "œuvre introuvable sur TMDB");
    let date = d["release_date"].as_str().or(d["first_air_date"].as_str());
    let poster_path = d["poster_path"].as_str().map(str::to_owned);
    let poster_hex = match &poster_path {
        Some(p) => tmdb.thumbnail(p).await.map(hex::encode),
        None => None,
    };
    Ok(Candidate {
        kind: kind.to_owned(),
        tmdb: id,
        title,
        year: date.and_then(|d| d.get(..4)?.parse().ok()),
        overview: String::new(),
        poster_path,
        poster_hex,
    })
}
