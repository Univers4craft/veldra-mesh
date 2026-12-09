//! Fiche TMDB d'une série suivie, pour l'appli « Suivi de séries » :
//! résumé, genres, chaîne, note, état (en cours, terminée…), dernier et
//! prochain épisode diffusés, saisons, et grande image de fond gardée sur
//! le disque (`fonds/<id>.jpg`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::tmdb::Tmdb;

const MAX_OVERVIEW: usize = 1200;
const MAX_GENRES: usize = 6;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Air {
    pub season: u16,
    pub episode: u16,
    #[serde(default)]
    pub name: String,
    /// « 2026-12-11 ».
    #[serde(default)]
    pub date: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct SeasonInfo {
    pub number: u16,
    #[serde(default)]
    pub name: String,
    pub episodes: u16,
    #[serde(default)]
    pub year: Option<u16>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Show {
    #[serde(default)]
    pub overview: String,
    #[serde(default)]
    pub genres: Vec<String>,
    /// « en_cours », « terminee », « annulee », « production » ou vide.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub network: String,
    /// Note TMDB sur 10, 0 sans votes.
    #[serde(default)]
    pub rating: f32,
    #[serde(default)]
    pub first_year: Option<u16>,
    #[serde(default)]
    pub last_year: Option<u16>,
    #[serde(default)]
    pub last: Option<Air>,
    #[serde(default)]
    pub next: Option<Air>,
    #[serde(default)]
    pub seasons: Vec<SeasonInfo>,
    /// Chemin TMDB de l'image de fond (téléchargée une fois).
    #[serde(default, skip_serializing)]
    pub backdrop_path: Option<String>,
}

impl Show {
    pub fn is_running(&self) -> bool {
        matches!(self.status.as_str(), "en_cours" | "production")
    }
}

fn year(d: &Value) -> Option<u16> {
    d.as_str()?.get(..4)?.parse().ok()
}

fn text(d: &Value, max: usize) -> String {
    d.as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(max)
        .collect()
}

fn air(d: &Value) -> Option<Air> {
    Some(Air {
        season: u16::try_from(d["season_number"].as_u64()?).ok()?,
        episode: u16::try_from(d["episode_number"].as_u64()?).ok()?,
        name: text(&d["name"], 200),
        date: text(&d["air_date"], 10),
    })
}

/// Réponse de `/tv/{id}` lue.
pub fn parse(d: &Value) -> Show {
    let status = match d["status"].as_str().unwrap_or_default() {
        "Returning Series" => "en_cours",
        "Ended" => "terminee",
        "Canceled" => "annulee",
        "In Production" | "Planned" | "Pilot" => "production",
        _ => "",
    };
    let list = |key: &str| -> Vec<String> {
        d[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|g| g["name"].as_str().map(|n| n.trim().to_owned()))
            .filter(|n| !n.is_empty())
            .take(MAX_GENRES)
            .collect()
    };
    let backdrop_path = d["backdrop_path"].as_str().map(str::to_owned);
    Show {
        overview: text(&d["overview"], MAX_OVERVIEW),
        genres: list("genres"),
        status: status.to_owned(),
        network: list("networks").into_iter().next().unwrap_or_default(),
        rating: d["vote_average"]
            .as_f64()
            .filter(|_| d["vote_count"].as_u64().unwrap_or(0) > 0)
            .unwrap_or(0.0) as f32,
        first_year: year(&d["first_air_date"]),
        last_year: year(&d["last_air_date"]),
        last: air(&d["last_episode_to_air"]),
        next: air(&d["next_episode_to_air"]),
        seasons: d["seasons"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| {
                let number = u16::try_from(s["season_number"].as_u64()?).ok()?;
                let episodes = u16::try_from(s["episode_count"].as_u64()?).ok()?;
                (number > 0 && episodes > 0).then(|| SeasonInfo {
                    number,
                    name: text(&s["name"], 120),
                    episodes,
                    year: year(&s["air_date"]),
                })
            })
            .collect(),
        backdrop_path,
    }
}

fn tv_id(work: &str) -> Option<&str> {
    let id = work.strip_prefix("tv:")?;
    (!id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit())).then_some(id)
}

/// Fichier de l'image de fond d'une série.
pub fn backdrop_file(dir: &Path, work: &str) -> Option<PathBuf> {
    tv_id(work).map(|id| dir.join("fonds").join(format!("{id}.jpg")))
}

/// Lit la série sur TMDB et garde son image de fond si on ne l'a pas encore.
pub async fn fetch(tmdb: &Tmdb, work: &str, dir: &Path) -> anyhow::Result<Show> {
    let id = tv_id(work).ok_or_else(|| anyhow::anyhow!("série inconnue"))?;
    let d = tmdb.get(&format!("/tv/{id}"), "language=fr-FR").await?;
    let show = parse(&d);
    if let (Some(path), Some(file)) = (&show.backdrop_path, backdrop_file(dir, work)) {
        if !file.exists() {
            if let Some(bytes) = tmdb.backdrop(path).await {
                let _ = std::fs::create_dir_all(dir.join("fonds"));
                super::write_file(&file, &bytes);
            }
        }
    }
    Ok(show)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn series_listing_read() {
        let d = json!({
            "overview": "Un gentleman cambrioleur.",
            "status": "Returning Series",
            "genres": [{ "name": "Crime" }, { "name": "Drame" }],
            "networks": [{ "name": "Netflix" }],
            "vote_average": 7.6, "vote_count": 2100,
            "first_air_date": "2021-01-08", "last_air_date": "2023-10-05",
            "last_episode_to_air": { "season_number": 3, "episode_number": 7, "name": "Fin", "air_date": "2023-10-05" },
            "next_episode_to_air": null,
            "backdrop_path": "/fond.jpg",
            "seasons": [
                { "season_number": 0, "episode_count": 2, "name": "Spéciaux" },
                { "season_number": 1, "episode_count": 5, "name": "Partie 1", "air_date": "2021-01-08" },
            ],
        });
        let s = parse(&d);
        assert_eq!(s.status, "en_cours");
        assert!(s.is_running());
        assert_eq!(s.genres, ["Crime", "Drame"]);
        assert_eq!(s.network, "Netflix");
        assert_eq!(s.first_year, Some(2021));
        assert_eq!(s.last.as_ref().map(|a| (a.season, a.episode)), Some((3, 7)));
        assert!(s.next.is_none());
        assert_eq!(s.seasons.len(), 1);
        assert_eq!(s.seasons[0].year, Some(2021));
        assert_eq!(backdrop_file(Path::new("/x"), "tv:12/../a"), None);
    }
}
