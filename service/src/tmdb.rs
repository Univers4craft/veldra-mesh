//! Search for a movie or series on TMDB, with the key that
//! the user stored in Settings > API keys (system keychain).
//! No key is provided with the software.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;
use veldra_core::keychain::Keychain;
use veldra_core::listing::{Category, MAX_IMAGE_BYTES};
use veldra_core::secrets::ApiKey;

use crate::import::text::encode;
use crate::release_name;

const API: &str = "https://api.themoviedb.org/3";
const POSTER: &str = "https://image.tmdb.org/t/p/w342";

/// What TMDB knows about a work.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub id: u64,
    /// "movie" or "tv".
    pub kind: &'static str,
    pub original_title: String,
    pub original_language: String,
    pub overview: String,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    pub runtime: Option<u32>,
    pub poster: Option<Vec<u8>>,
}

/// Additional info of a share, kept in `shares.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Info {
    pub tmdb: u64,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub original_title: String,
    #[serde(default)]
    pub original_language: String,
    pub overview: String,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    pub runtime: Option<u32>,
    pub poster_hex: Option<String>,
}

impl Info {
    pub fn found(&self) -> Found {
        Found {
            id: self.tmdb,
            kind: if self.kind == "tv" { "tv" } else { "movie" },
            original_title: self.original_title.clone(),
            original_language: self.original_language.clone(),
            overview: self.overview.clone(),
            year: self.year,
            genres: self.genres.clone(),
            runtime: self.runtime,
            poster: self.poster_hex.as_deref().and_then(|h| hex::decode(h).ok()),
        }
    }
}

impl From<Found> for Info {
    fn from(f: Found) -> Self {
        Self {
            tmdb: f.id,
            kind: f.kind.to_owned(),
            original_title: f.original_title,
            original_language: f.original_language,
            overview: f.overview,
            year: f.year,
            genres: f.genres,
            runtime: f.runtime,
            poster_hex: f.poster.map(hex::encode),
        }
    }
}

/// TMDB tolerates about forty requests per second: we stay at half
/// of that, to never be rate limited.
const RATE_WINDOW: Duration = Duration::from_secs(1);
const RATE_MAX: usize = 20;

#[derive(Default)]
struct RateLimit {
    sent: std::sync::Mutex<std::collections::VecDeque<Instant>>,
}

impl RateLimit {
    async fn wait(&self) {
        loop {
            let pause = {
                let mut sent = self.sent.lock().unwrap_or_else(|e| e.into_inner());
                let now = Instant::now();
                while sent
                    .front()
                    .is_some_and(|t| now.duration_since(*t) >= RATE_WINDOW)
                {
                    sent.pop_front();
                }
                if sent.len() < RATE_MAX {
                    sent.push_back(now);
                    return;
                }
                RATE_WINDOW.saturating_sub(now.duration_since(sent[0]))
            };
            tokio::time::sleep(pause.max(Duration::from_millis(50))).await;
        }
    }
}

pub struct Tmdb {
    client: reqwest::Client,
    key: String,
    rate: RateLimit,
}

/// One search of the cascade.
#[derive(Debug, Clone, PartialEq)]
struct Attempt {
    /// "movie", "tv" or "multi".
    kind: &'static str,
    title: String,
    year: Option<u16>,
    language: &'static str,
}

impl Tmdb {
    /// Reads the key from the keychain (blocking). `None` without a key.
    pub fn from_keychain() -> Option<Self> {
        let key = ApiKey::Tmdb.get(&Keychain).ok()??;
        let client = crate::vpn::client()
            .timeout(Duration::from_secs(15))
            .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
            .build()
            .ok()?;
        Some(Self {
            client,
            key,
            rate: RateLimit::default(),
        })
    }

    pub(crate) async fn get(&self, path: &str, query: &str) -> anyhow::Result<Value> {
        let mut retried = false;
        for _ in 0..4 {
            self.rate.wait().await;
            // "API Key" (v3) or read token (v4, JWT format).
            let request = if self.key.starts_with("eyJ") {
                self.client
                    .get(format!("{API}{path}?{query}"))
                    .bearer_auth(&self.key)
            } else {
                // TMDB only accepts the v3 key as a parameter: reqwest encodes it.
                self.client
                    .get(format!("{API}{path}?{query}"))
                    .query(&[("api_key", self.key.as_str())])
            };
            // The address (which contains the v3 key) must never end up in an
            // error message or a log.
            // Transient cut (timeout, lost connection): one more attempt.
            let response = match request.send().await {
                Ok(r) => r,
                Err(_) if !retried => {
                    retried = true;
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                Err(e) => return Err(e.without_url().into()),
            };
            match response.status() {
                reqwest::StatusCode::UNAUTHORIZED => anyhow::bail!("clé TMDB refusée"),
                reqwest::StatusCode::TOO_MANY_REQUESTS => {
                    let wait = response
                        .headers()
                        .get("retry-after")
                        .and_then(|v| v.to_str().ok()?.parse::<u64>().ok())
                        .unwrap_or(10)
                        .min(60);
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
                _ => {
                    return Ok(response
                        .error_for_status()
                        .map_err(|e| e.without_url())?
                        .json()
                        .await
                        .map_err(|e| e.without_url())?)
                }
            }
        }
        anyhow::bail!("TMDB limite les requêtes")
    }

    /// Searches for a work from a listing's title. `Ok(None)`: no
    /// reliable match; `Err`: TMDB unreachable (we will retry).
    pub async fn lookup(
        &self,
        category: Category,
        raw_title: &str,
        year: Option<u16>,
    ) -> anyhow::Result<Option<Found>> {
        if !matches!(category, Category::Film | Category::Series) {
            return Ok(None);
        }
        let release = release_name::parse(raw_title);
        if release.title.is_empty() || release.not_video {
            return Ok(None);
        }
        let series = release.series || category == Category::Series;
        // The year from the file name first. For a series, the listing's
        // is often that of a season, or an old mistake: we
        // do not use it.
        let year = if release.series {
            release.year
        } else {
            release.year.or(year)
        };
        for attempt in cascade(&release.title, year, series, release.series) {
            let path = format!("/search/{}", attempt.kind);
            let mut query = format!(
                "query={}&language={}&include_adult=false",
                encode(&attempt.title),
                attempt.language
            );
            if let Some(y) = attempt.year {
                let param = if attempt.kind == "tv" {
                    "first_air_date_year"
                } else {
                    "primary_release_year"
                };
                query.push_str(&format!("&{param}={y}"));
            }
            let results = self.get(&path, &query).await?;
            let tied = close_matches(&results, &attempt.title, year, attempt.kind);
            let hit = match tied.as_slice() {
                [] => continue,
                [one] => *one,
                _ => {
                    // Namesakes: each one's number of seasons tells them apart.
                    let mut seasons = Vec::new();
                    for r in &tied {
                        let is_tv = attempt.kind == "tv" || r["media_type"] == "tv";
                        let n = match (is_tv && release.season.is_some(), r["id"].as_u64()) {
                            (true, Some(id)) => self
                                .get(&format!("/tv/{id}"), "language=fr-FR")
                                .await
                                .ok()
                                .and_then(|d| d["number_of_seasons"].as_u64()),
                            _ => None,
                        };
                        seasons.push(n);
                    }
                    match break_tie(&tied, attempt.kind, &seasons, release.season) {
                        Some(r) => r,
                        None => continue,
                    }
                }
            };
            let kind = match attempt.kind {
                "multi" if hit["media_type"] == "tv" => "tv",
                "multi" => "movie",
                k => k,
            };
            let id = hit["id"].as_u64().unwrap_or(0);
            if id == 0 {
                continue;
            }
            return self.details(kind, id).await.map(Some);
        }
        Ok(None)
    }

    /// Info of a work known by its TMDB identifier ("movie" or "tv").
    pub async fn details(&self, kind: &'static str, id: u64) -> anyhow::Result<Found> {
        let details = self.get(&format!("/{kind}/{id}"), "language=fr-FR").await?;
        let mut found = parse_details(&details);
        found.id = id;
        found.kind = kind;
        let mut poster = details["poster_path"].as_str().map(str::to_owned);
        // No summary or poster in French: those of the English
        // version are better than nothing.
        if found.overview.is_empty() || poster.is_none() {
            let en = self.get(&format!("/{kind}/{id}"), "language=en-US").await?;
            if found.overview.is_empty() {
                found.overview = en["overview"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .to_owned();
            }
            poster = poster.or_else(|| en["poster_path"].as_str().map(str::to_owned));
        }
        if let Some(path) = poster {
            found.poster = self.poster(&path).await;
        }
        Ok(found)
    }

    /// Posters come from the image server, outside the API limit.
    async fn poster(&self, path: &str) -> Option<Vec<u8>> {
        self.image(POSTER, path).await
    }

    /// Small poster (width 92): catalogue requests.
    pub async fn thumbnail(&self, path: &str) -> Option<Vec<u8>> {
        if !safe_image_path(path) {
            return None;
        }
        self.image("https://image.tmdb.org/t/p/w92", path).await
    }

    /// Large background image (780 px wide) of a work.
    pub async fn backdrop(&self, path: &str) -> Option<Vec<u8>> {
        if !safe_image_path(path) {
            return None;
        }
        self.image("https://image.tmdb.org/t/p/w780", path).await
    }

    async fn image(&self, base: &str, path: &str) -> Option<Vec<u8>> {
        let bytes = self
            .client
            .get(format!("{base}{path}"))
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?
            .bytes()
            .await
            .ok()?;
        (bytes.len() <= MAX_IMAGE_BYTES).then(|| bytes.to_vec())
    }
}

/// Searches to try, in order, until the first reliable result.
/// `sure_series`: season or episode mark in the name; we then never
/// search for a movie.
fn cascade(title: &str, year: Option<u16>, series: bool, sure_series: bool) -> Vec<Attempt> {
    let (main, other) = if series {
        ("tv", "movie")
    } else {
        ("movie", "tv")
    };
    let a = |kind, title: &str, year, language| Attempt {
        kind,
        title: title.to_owned(),
        year,
        language,
    };
    let mut list = vec![a(main, title, year, "fr-FR")];
    if year.is_some() {
        list.push(a(main, title, None, "fr-FR"));
    }
    list.push(a(main, title, None, "en-US"));
    // "Animal Kingdom US": country added by broadcasters.
    for suffix in [" US", " UK"] {
        if let Some(bare) = title.strip_suffix(suffix) {
            list.push(a(main, bare, year, "fr-FR"));
        }
    }
    for part in title_parts(title) {
        list.push(a(main, &part, year, "fr-FR"));
        list.push(a(main, &part, None, "fr-FR"));
    }
    if !sure_series {
        list.push(a(other, title, None, "fr-FR"));
        list.push(a("multi", title, None, "fr-FR"));
    }
    list.dedup();
    list
}

/// Parts of the title around the first ":" or " - ": "Furiosa - A Mad
/// Max Saga" → "Furiosa", "A Mad Max Saga"; "Betty Boop: Minnie The
/// Moocher" → "Betty Boop", "Minnie The Moocher".
fn title_parts(title: &str) -> Vec<String> {
    let Some((cut, sep)) = [" : ", ": ", " - ", " – "]
        .iter()
        .filter_map(|sep| title.find(sep).map(|i| (i, sep.len())))
        .min()
    else {
        return Vec::new();
    };
    [&title[..cut], &title[cut + sep..]]
        .iter()
        .map(|p| p.trim())
        .filter(|p| p.chars().count() >= 2)
        .map(str::to_owned)
        .collect()
}

/// Title and year taken from a file or folder name:
/// "22.Jump.Street.2014.1080p.FRENCH" → ("22 Jump Street", 2014).
pub fn guess(raw: &str) -> (String, Option<u16>) {
    let r = release_name::parse(raw);
    (r.title, r.year)
}

/// Minimum score to accept a result.
const THRESHOLD: i32 = 72;
/// Minimum gap between the two best: below that, it is ambiguous.
const MARGIN: i32 = 3;

/// Best close enough result. The title is compared to all its forms
/// (translated, original), the year adjusts the score (one year off tolerated) and
/// popularity breaks ties a little. Two results too close: refusal,
/// rather than a wrong poster (see `close_matches` to tell them apart).
#[cfg(test)]
fn best_match<'a>(
    results: &'a Value,
    title: &str,
    year: Option<u16>,
    kind: &str,
) -> Option<&'a Value> {
    match close_matches(results, title, year, kind).as_slice() {
        [one] => Some(one),
        _ => None,
    }
}

/// Results close enough to the title: the best, and those close behind it
/// (namesakes: "The Equalizer" of 1985 and of 2021). Empty if none
/// is similar enough. No "by guess" acceptance (first result of the
/// right year): it attached wrong listings.
fn close_matches<'a>(
    results: &'a Value,
    title: &str,
    year: Option<u16>,
    kind: &str,
) -> Vec<&'a Value> {
    let wanted = normalize(title);
    let Some(list) = results["results"].as_array() else {
        return Vec::new();
    };
    let candidates = list
        .iter()
        .take(20)
        .filter(|r| kind != "multi" || matches!(r["media_type"].as_str(), Some("movie" | "tv")));
    let mut scored: Vec<(i32, &Value)> = candidates
        .map(|r| (score(r, &wanted, year, kind), r))
        .collect();
    scored.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
    let Some(&(best, _)) = scored.first() else {
        return Vec::new();
    };
    if best < THRESHOLD {
        return Vec::new();
    }
    scored
        .into_iter()
        .take_while(|(s, _)| *s > best - MARGIN)
        .take(3)
        .map(|(_, r)| r)
        .collect()
}

/// Among tied namesakes, the one the torrent aims at: a series that
/// does have the season in the file name, otherwise the most recent (series
/// torrents are mostly ongoing broadcasts); for a movie, the most
/// popular if clearly so.
fn break_tie<'a>(
    tied: &[&'a Value],
    kind: &str,
    seasons: &[Option<u64>],
    season: Option<u16>,
) -> Option<&'a Value> {
    let mut keep: Vec<&Value> = tied
        .iter()
        .zip(seasons)
        .filter(|(_, n)| match (season, n) {
            (Some(s), Some(n)) => *n >= u64::from(s),
            _ => true,
        })
        .map(|(r, _)| *r)
        .collect();
    if keep.is_empty() {
        keep = tied.to_vec();
    }
    if keep.len() == 1 {
        return keep.first().copied();
    }
    let tv = |r: &Value| kind == "tv" || r["media_type"] == "tv";
    if keep.iter().all(|r| tv(r)) {
        return keep.into_iter().max_by_key(|r| year_of(r).unwrap_or(0));
    }
    let pop = |r: &Value| r["popularity"].as_f64().unwrap_or(0.0);
    keep.sort_by(|a, b| pop(b).total_cmp(&pop(a)));
    (pop(keep[0]) >= 1.5 * pop(keep[1])).then(|| keep[0])
}

fn year_of(r: &Value) -> Option<u16> {
    ["release_date", "first_air_date"]
        .iter()
        .filter_map(|k| r[*k].as_str()?.get(..4)?.parse::<u16>().ok())
        .next()
}

fn score(r: &Value, wanted: &str, year: Option<u16>, kind: &str) -> i32 {
    let title = ["title", "original_title", "name", "original_name"]
        .iter()
        .filter_map(|k| r[*k].as_str())
        .map(|name| title_score(wanted, &normalize(name)))
        .max()
        .unwrap_or(0);
    let tv = kind == "tv" || r["media_type"] == "tv";
    let years = match (year, year_of(r)) {
        (Some(y), Some(f)) if y == f => 15,
        (Some(y), Some(f)) if y.abs_diff(f) <= 1 => 8,
        // A series started before the file's year (next season).
        (Some(y), Some(f)) if tv && f < y => 0,
        (Some(_), Some(_)) => -40,
        // Year known but absent at TMDB: doubtful listing (collection,
        // character) rather than the work searched for.
        (Some(_), None) => -35,
        _ => 0,
    };
    let popularity = r["popularity"].as_f64().unwrap_or(0.0).max(0.0);
    // Popularity tells namesakes apart (obscure copy versus well-known movie).
    let bonus = ((1.0 + popularity).ln() * 4.0).min(16.0) as i32;
    title + years + bonus
}

pub(crate) fn normalize(s: &str) -> String {
    // Possessive apostrophe stuck on ("Grey's" → "greys"), elision
    // separated ("d'Amélie" → "d amelie", "L'Âme" → "l ame"), other
    // punctuation = space ("Monte-Cristo" → "monte cristo"), accents
    // removed.
    let chars: Vec<char> = s.nfkd().collect();
    let mut words = String::with_capacity(s.len());
    for (i, &c) in chars.iter().enumerate() {
        if matches!(c, '\'' | '’' | '`') {
            let possessive = matches!(chars.get(i + 1), Some('s' | 'S'))
                && !chars.get(i + 2).is_some_and(|c| c.is_alphanumeric());
            if !possessive {
                // Elision: the preceding letter leaves with the apostrophe.
                let last_word = words.rsplit(' ').next().unwrap_or_default();
                if last_word.chars().count() == 1 {
                    let keep = words.len() - last_word.len();
                    words.truncate(keep);
                }
                words.push(' ');
            }
        } else if unicode_normalization::char::is_combining_mark(c) {
        } else if c.is_alphanumeric() {
            words.extend(c.to_lowercase());
        } else {
            words.push(' ');
        }
    }
    const SMALL: [&str; 12] = [
        "the", "a", "an", "le", "la", "les", "un", "une", "and", "et", "l", "of",
    ];
    words
        .split_whitespace()
        .filter(|word| !SMALL.contains(word))
        .collect::<Vec<_>>()
        .join(" ")
}

fn title_score(wanted: &str, found: &str) -> i32 {
    if wanted == found {
        return 100;
    }
    // Without spaces: "battleshippotemkin", "elephantsdream".
    if wanted.replace(' ', "") == found.replace(' ', "") {
        return 95;
    }
    let wanted: std::collections::HashSet<_> = wanted.split_whitespace().collect();
    let found: std::collections::HashSet<_> = found.split_whitespace().collect();
    // A title contained in the other (subtitle missing): good score, the
    // worse the more extra words remain ("Stranger Things" is not
    // "Other Worlds: A Stranger Things Adventure").
    let (small, big) = if wanted.len() <= found.len() {
        (&wanted, &found)
    } else {
        (&found, &wanted)
    };
    // Only if the short title is at least half of the long one: "Bare
    // Hands" is not "The Oily Man Who I Can Heal with My Bare Hands".
    if !small.is_empty() && small.is_subset(big) && small.len() * 2 >= big.len() {
        return 50 + (40 * small.len() / big.len()) as i32;
    }
    let common = wanted.intersection(&found).count();
    let total = wanted.union(&found).count();
    (common * 90).checked_div(total).unwrap_or(0) as i32
}

fn parse_details(d: &Value) -> Found {
    let year = ["release_date", "first_air_date"]
        .iter()
        .filter_map(|k| d[*k].as_str()?.get(..4)?.parse().ok())
        .next();
    let runtime = d["runtime"]
        .as_u64()
        .or_else(|| d["episode_run_time"].as_array()?.first()?.as_u64())
        .filter(|m| *m > 0)
        .map(|m| m as u32);
    let text = |k: &str| d[k].as_str().unwrap_or_default().trim().to_owned();
    Found {
        id: 0,
        kind: if d["first_air_date"].is_string() {
            "tv"
        } else {
            "movie"
        },
        original_title: [text("original_title"), text("original_name")]
            .into_iter()
            .find(|t| !t.is_empty())
            .unwrap_or_default(),
        original_language: text("original_language"),
        overview: d["overview"].as_str().unwrap_or_default().trim().to_owned(),
        year,
        genres: d["genres"]
            .as_array()
            .map(|g| {
                g.iter()
                    .filter_map(|g| g["name"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default(),
        runtime,
        poster: None,
    }
}

/// Safe TMDB image path ("/abc123.jpg").
fn safe_image_path(path: &str) -> bool {
    path.starts_with('/')
        && path.len() <= 64
        && path[1..]
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn title_and_year_of_a_name() {
        assert_eq!(
            guess("22 Jump Street (2014)"),
            ("22 Jump Street".into(), Some(2014))
        );
        assert_eq!(
            guess("22.Jump.Street.2014.1080p.FRENCH.x264"),
            ("22 Jump Street".into(), Some(2014))
        );
        assert_eq!(
            guess("2001 l'odyssée de l'espace"),
            ("2001 l'odyssée de l'espace".into(), None)
        );
        assert_eq!(guess("Nosferatu"), ("Nosferatu".into(), None));
    }

    #[test]
    fn picks_a_sure_result() {
        let r = json!({ "results": [
            { "title": "Autre chose", "release_date": "2014-06-04" },
            { "title": "22 Jump Street", "release_date": "2014-06-04", "id": 187017 }
        ]});
        assert_eq!(
            best_match(&r, "22 Jump Street", Some(2014), "movie").unwrap()["id"],
            187017
        );
        assert!(best_match(&r, "Inconnu", None, "movie").is_none());
        // Same year, translated title: accepted.
        let fr = json!({ "results": [{ "title": "Le Voyage", "release_date": "1902-09-01" }] });
        assert!(best_match(&fr, "A Trip to the Moon", Some(1902), "movie").is_none());
        let both = json!({ "results": [{ "title": "Le Voyage dans la Lune",
            "original_title": "A Trip to the Moon", "release_date": "1902-09-01" }] });
        assert!(best_match(&both, "A Trip to the Moon", Some(1902), "movie").is_some());
        assert!(best_match(&fr, "A Trip to the Moon", Some(1950), "movie").is_none());
    }

    #[test]
    fn recognizes_accents_articles_and_subtitles() {
        let r = json!({ "results": [{
            "title": "Le Fabuleux Destin d'Amélie Poulain", "release_date": "2001-04-25", "id": 194
        }]});
        assert_eq!(
            best_match(&r, "Amelie Poulain", Some(2001), "movie").unwrap()["id"],
            194
        );
    }

    #[test]
    fn lit_les_details() {
        let d = json!({ "overview": " Résumé. ", "release_date": "2014-06-04", "runtime": 112,
                        "genres": [{ "name": "Comédie" }, { "name": "Action" }] });
        let f = parse_details(&d);
        assert_eq!(f.overview, "Résumé.");
        assert_eq!(f.year, Some(2014));
        assert_eq!(f.genres, ["Comédie", "Action"]);
        assert_eq!(f.runtime, Some(112));
    }

    #[test]
    fn original_title_and_language() {
        let d = json!({ "original_title": "Le Fabuleux Destin d'Amélie Poulain",
                        "original_language": "fr", "release_date": "2001-04-25" });
        let f = parse_details(&d);
        assert_eq!(f.original_title, "Le Fabuleux Destin d'Amélie Poulain");
        assert_eq!(f.original_language, "fr");
        assert_eq!(f.kind, "movie");
        let tv = parse_details(&json!({ "original_name": "Silo", "first_air_date": "2023-05-04" }));
        assert_eq!((tv.original_title.as_str(), tv.kind), ("Silo", "tv"));
    }

    fn movie(id: u64, title: &str, date: &str, popularity: f64) -> Value {
        json!({ "id": id, "title": title, "original_title": title,
                "release_date": date, "popularity": popularity })
    }

    fn show(id: u64, name: &str, date: &str, popularity: f64) -> Value {
        json!({ "id": id, "name": name, "original_name": name,
                "first_air_date": date, "popularity": popularity })
    }

    fn pick(results: Vec<Value>, title: &str, year: Option<u16>, kind: &str) -> Option<u64> {
        let r = json!({ "results": results });
        best_match(&r, title, year, kind).and_then(|v| v["id"].as_u64())
    }

    #[test]
    fn score_of_real_cases() {
        // Remake: the year tells them apart.
        let crow = || {
            vec![
                movie(1, "The Crow", "1994-05-11", 30.0),
                movie(2, "The Crow", "2024-08-21", 40.0),
            ]
        };
        assert_eq!(pick(crow(), "The Crow", Some(2024), "movie"), Some(2));
        assert_eq!(pick(crow(), "The Crow", Some(1994), "movie"), Some(1));
        // Without a year, two namesakes of similar popularity: refusal.
        assert_eq!(pick(crow(), "The Crow", None, "movie"), None);
        // Without a year, a much better known namesake wins.
        let atlas = vec![
            movie(3, "Atlas", "2024-05-23", 400.0),
            movie(4, "Atlas", "2021-01-01", 0.5),
        ];
        assert_eq!(pick(atlas, "Atlas", None, "movie"), Some(3));
        // Year off by one (released late December / early January).
        assert_eq!(
            pick(
                vec![movie(5, "Nosferatu", "2024-12-25", 50.0)],
                "Nosferatu",
                Some(2025),
                "movie"
            ),
            Some(5)
        );
        // Contradictory year: refusal.
        assert_eq!(
            pick(
                vec![movie(6, "Smoke", "1995-06-09", 10.0)],
                "Smoke",
                Some(2025),
                "movie"
            ),
            None
        );
        // Series: season 3 clearly comes after the first broadcast.
        assert_eq!(
            pick(
                vec![show(7, "Silo", "2023-05-04", 90.0)],
                "Silo",
                Some(2025),
                "tv"
            ),
            Some(7)
        );
        // French title against English original title.
        let r = vec![json!({ "id": 8, "title": "Le Comte de Monte-Cristo",
                             "original_title": "Le Comte de Monte-Cristo", "release_date": "2024-06-28" })];
        assert_eq!(
            pick(r, "Le Comte de Monte Cristo", Some(2024), "movie"),
            Some(8)
        );
        // Subtitle absent from the file name.
        let r = vec![json!({ "id": 9, "title": "Furiosa : Une saga Mad Max",
            "original_title": "Furiosa: A Mad Max Saga", "release_date": "2024-05-22", "popularity": 80.0 })];
        assert_eq!(
            pick(r.clone(), "Furiosa A Mad Max Saga", Some(2024), "movie"),
            Some(9)
        );
        assert_eq!(pick(r, "Furiosa Mad Max", Some(2024), "movie"), Some(9));
        // Title drowned in a much longer title: refusal.
        let r = vec![movie(
            29,
            "The Oily Man Who I Can Heal with My Bare Hands",
            "2024-10-31",
            1.0,
        )];
        assert_eq!(pick(r, "Bare Hands", Some(2024), "movie"), None);
        // Accents and apostrophes.
        let r = vec![show(10, "Grey's Anatomy", "2005-03-27", 500.0)];
        assert_eq!(pick(r, "Greys Anatomy", None, "tv"), Some(10));
        // Acronyms: "Chicago P.D.", elision: "L'Âme idéale".
        let r = vec![json!({ "id": 30, "name": "Chicago Police Department",
            "original_name": "Chicago P.D.", "first_air_date": "2014-01-08", "popularity": 60.0 })];
        assert_eq!(pick(r, "Chicago PD", None, "tv"), Some(30));
        assert_eq!(normalize("L'Âme idéale"), normalize("L Ame Ideale"));
        assert_eq!(
            normalize("Le Fabuleux Destin d'Amélie Poulain"),
            "fabuleux destin amelie poulain"
        );
        // Article removed: "The Penguin" / "Penguin".
        let r = vec![show(11, "The Penguin", "2024-09-19", 200.0)];
        assert_eq!(pick(r, "Penguin", Some(2024), "tv"), Some(11));
        // Unrelated title: refusal even with the right year.
        let r = vec![
            movie(12, "Autre chose", "2024-01-01", 5.0),
            movie(13, "Encore autre", "2024-01-01", 5.0),
        ];
        assert_eq!(pick(r, "Corbeaux", Some(2024), "movie"), None);
        // Multi search: people are ignored.
        let r = vec![
            json!({ "id": 14, "media_type": "person", "name": "Lucifer", "popularity": 900.0 }),
            json!({ "id": 15, "media_type": "tv", "name": "Lucifer", "first_air_date": "2016-01-25", "popularity": 300.0 }),
        ];
        assert_eq!(pick(r, "Lucifer", None, "multi"), Some(15));
    }

    #[test]
    fn score_of_observed_failures() {
        // Obscure copy with the same title and year: the best known.
        let r = vec![
            movie(20, "L'Astronaute", "2025-04-01", 3.5),
            movie(21, "The Astronaut", "2025-01-01", 0.07),
        ];
        // ("L'Astronaute" has the original title "The Astronaut".)
        let r: Vec<Value> = r
            .into_iter()
            .map(|mut v| {
                v["original_title"] = json!("The Astronaut");
                v
            })
            .collect();
        assert_eq!(pick(r, "The Astronaut", Some(2025), "movie"), Some(20));
        let recruit = vec![
            show(22, "The Recruit", "2022-12-16", 15.9),
            show(23, "The Recruit", "2014-01-01", 1.0),
        ];
        assert_eq!(pick(recruit, "The Recruit", None, "tv"), Some(22));
        // "&" versus "and".
        let r = vec![json!({ "id": 24, "name": "Vrais voisins, faux amis",
            "original_name": "Your Friends & Neighbors", "first_air_date": "2025-04-11", "popularity": 26.0 })];
        assert_eq!(pick(r, "Your Friends and Neighbors", None, "tv"), Some(24));
        // Title drowned in another longer one: not the series itself.
        let r = vec![show(
            25,
            "Other Worlds: A Stranger Things Adventure",
            "2013-01-01",
            0.5,
        )];
        assert_eq!(pick(r, "Stranger Things", None, "tv"), None);
        // Stuck words.
        let r = vec![movie(26, "Battleship Potemkin", "1925-12-24", 9.0)];
        assert_eq!(pick(r, "BattleshipPotemkin", None, "movie"), Some(26));
        // Known year, TMDB listing without a date (collection): refusal.
        let r = vec![json!({ "id": 27, "title": "Betty Boop", "popularity": 1.0 })];
        assert_eq!(pick(r, "Betty Boop", Some(1932), "movie"), None);
        // The first "same year" result is never taken for a series.
        let r = vec![show(
            28,
            "Fehér galambok fekete városban",
            "1923-01-01",
            0.1,
        )];
        assert_eq!(pick(r, "Black Doves", Some(1923), "tv"), None);
    }

    #[test]
    fn breaks_ties_between_homonyms() {
        let old = show(1, "The Equalizer", "1985-09-18", 20.0);
        let new = show(2, "The Equalizer", "2021-02-07", 25.0);
        let tied = [&old, &new];
        // Season 4: only the recent version has that many.
        assert_eq!(
            break_tie(&tied, "tv", &[Some(4), Some(5)], Some(5)).unwrap()["id"],
            2
        );
        assert_eq!(
            break_tie(&tied, "tv", &[Some(4), Some(2)], Some(3)).unwrap()["id"],
            1
        );
        // Without a season: the most recent.
        assert_eq!(
            break_tie(&tied, "tv", &[None, None], None).unwrap()["id"],
            2
        );
        // Movies: the most popular if clearly so, otherwise nothing.
        let a = movie(3, "Spiral", "2021-05-12", 60.0);
        let b = movie(4, "Spiral", "2021-03-01", 5.0);
        assert_eq!(
            break_tie(&[&a, &b], "movie", &[None, None], None).unwrap()["id"],
            3
        );
        let c = movie(5, "Spiral", "2021-03-01", 50.0);
        assert!(break_tie(&[&a, &c], "movie", &[None, None], None).is_none());
    }

    #[test]
    fn search_cascade() {
        let c = cascade("Furiosa - A Mad Max Saga", Some(2024), false, false);
        let first = &c[0];
        assert_eq!(
            (first.kind, first.year, first.language),
            ("movie", Some(2024), "fr-FR")
        );
        assert!(c.iter().any(|a| a.title == "Furiosa"));
        assert!(c.iter().any(|a| a.language == "en-US"));
        assert!(c.iter().any(|a| a.kind == "tv"));
        assert!(c.iter().any(|a| a.title == "A Mad Max Saga"));
        assert_eq!(c.last().unwrap().kind, "multi");
        // Season mark: never a movie or mixed search.
        let s = cascade("Silo", None, true, true);
        assert_eq!(s[0].kind, "tv");
        assert!(s.iter().all(|a| a.kind == "tv" && a.year.is_none()));
    }
}

#[cfg(test)]
mod live {
    //! Real test against TMDB (keychain key): `cargo test -p veldrad
    //! tmdb::live -- --ignored --nocapture`.
    use super::*;

    #[test]
    #[ignore]
    fn real_cases_online() {
        let Some(tmdb) = Tmdb::from_keychain() else {
            eprintln!("no TMDB key");
            return;
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let cases: &[(&str, Option<u16>, Category)] = &[
            ("One.Battle.After.Another.2025.MULTi.TRUEFRENCH.2160p.HDR.DV.WEB-DL.Dolby.Atmos.H265-Slay3R.mkv", None, Category::Film),
            ("The.Astronaut.2025.MULTi.1080p.WEB.H264-SUPPLY.mkv", None, Category::Film),
            ("Playdate.2025.MULTi.VF2.HDR.2160p.WEB.H265-SUPPLY.mkv", None, Category::Film),
            ("The.Amateur.2025.Multi.Vf2.720P.-WEBRIP.mkv", None, Category::Film),
            ("L.Ame.Ideale.2025.VFF.720P. WEBRIP.mkv", None, Category::Film),
            ("Stranger.Things.S02.MULTi.1080p.WEB.x264-FW", Some(2013), Category::Film),
            ("[ Torrent911.ms ] Black.Doves.S01.FRENCH.WEBRip.x264", Some(1923), Category::Film),
            ("1923.S02E04.FRENCH.WEBRip.x264.mp4", Some(2010), Category::Film),
            ("NCIS.S12.MULTi.1080p.10bit.WEBRiP.x265.HEVC.DDP5.1.AvALoN", Some(2006), Category::Film),
            ("The.Recruit.S02.FRENCH.WEBRip.x264", None, Category::Film),
            ("Your.Friends.and.Neighbors.S02E09.FRENCH.WEBRip.x264.mp4", None, Category::Film),
            ("Paradise.S02.MULTi.VFF.1080p.WEB.EAC3.5.1.H264-TFA", None, Category::Film),
            ("Dexter---Resurrection---S01e03---French---Backseat-Driver-WEBRIP.mp4", None, Category::Film),
            ("Elsbeth.S03E08.FRENCH.WEBRip.x264.mp4", Some(2025), Category::Film),
            ("Tracker.2024.S03E18.FRENCH.WEBRip.x264.mp4", Some(2024), Category::Film),
            ("Fallout.2024.S02E07.FRENCH.WEBRip.x264.mp4", Some(2024), Category::Film),
            ("BattleshipPotemkin", None, Category::Film),
            ("love-in-the--time-of-civil-war-2014", None, Category::Film),
            ("Betty Boop: Minnie The Moocher", Some(1932), Category::Film),
        ];
        for (raw, year, cat) in cases {
            let r = release_name::parse(raw);
            let found = rt.block_on(tmdb.lookup(*cat, raw, *year));
            match found {
                Ok(Some(f)) => eprintln!(
                    "OK   {:<40} {:?} → {} {} ({:?})",
                    r.title, r.year, f.kind, f.original_title, f.year
                ),
                Ok(None) => eprintln!("NONE {:<40} {:?} series={}", r.title, r.year, r.series),
                Err(e) => eprintln!("ERR  {:<40} {e:#}", r.title),
            }
        }
    }
}

#[cfg(test)]
mod live_recheck {
    use super::*;

    /// Compares old results (TSV file: category, name, year, id)
    /// with the current search. `VELDRA_RECHECK=path`.
    #[test]
    #[ignore]
    fn compares_old_results() {
        let Ok(path) = std::env::var("VELDRA_RECHECK") else {
            return;
        };
        let Some(tmdb) = Tmdb::from_keychain() else {
            return;
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let (mut same, mut diff, mut none) = (0, 0, 0);
        for line in std::fs::read_to_string(path).unwrap().lines() {
            let f: Vec<&str> = line.split('\t').collect();
            let cat = Category::parse(f[0]).unwrap_or(Category::Film);
            let old: u64 = f[3].parse().unwrap_or(0);
            match rt.block_on(tmdb.lookup(cat, f[1], None)) {
                Ok(Some(n)) if n.id == old => same += 1,
                Ok(Some(n)) => {
                    diff += 1;
                    eprintln!(
                        "DIFF {} | old {old} | new {} {} {:?}",
                        f[1], n.id, n.original_title, n.year
                    );
                }
                Ok(None) => {
                    none += 1;
                    eprintln!("NONE {} | old {old}", f[1]);
                }
                Err(e) => eprintln!("ERR {e:#}"),
            }
        }
        eprintln!("identical {same}, different {diff}, no longer found {none}");
    }
}

#[cfg(test)]
mod live_diag {
    //! Why a name is not recognized: for each line of the file
    //! `VELDRA_DIAG` ("film|serie <tab> name"), the parsed title, then for each
    //! attempt of the cascade the five best results and their score.
    //! `VELDRA_DIAG=noms.tsv cargo test -p veldrad tmdb::live_diag -- --ignored --nocapture`
    use super::*;

    #[test]
    #[ignore]
    fn online_diagnostic() {
        let (Some(tmdb), Ok(path)) = (Tmdb::from_keychain(), std::env::var("VELDRA_DIAG")) else {
            eprintln!("TMDB key or VELDRA_DIAG missing");
            return;
        };
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let text = std::fs::read_to_string(path).unwrap();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (cat, raw) = line.split_once('\t').unwrap_or(("film", line));
            let cat = if cat == "serie" {
                Category::Series
            } else {
                Category::Film
            };
            let r = release_name::parse(raw);
            eprintln!(
                "\n### {raw}\n    read: \"{}\" year {:?} series {} not_video {}",
                r.title, r.year, r.series, r.not_video
            );
            match rt.block_on(tmdb.lookup(cat, raw, None)) {
                Ok(Some(f)) => {
                    eprintln!(
                        "    => FOUND {} {} ({:?})",
                        f.kind, f.original_title, f.year
                    );
                    continue;
                }
                Ok(None) => eprintln!("    => NONE"),
                Err(e) => {
                    eprintln!("    => ERROR {e:#}");
                    continue;
                }
            }
            let series = r.series || cat == Category::Series;
            let year = r.year;
            for a in cascade(&r.title, year, series, r.series)
                .into_iter()
                .take(4)
            {
                let mut q = format!(
                    "query={}&language={}&include_adult=false",
                    encode(&a.title),
                    a.language
                );
                if let Some(y) = a.year {
                    let p = if a.kind == "tv" {
                        "first_air_date_year"
                    } else {
                        "primary_release_year"
                    };
                    q.push_str(&format!("&{p}={y}"));
                }
                let Ok(res) = rt.block_on(tmdb.get(&format!("/search/{}", a.kind), &q)) else {
                    continue;
                };
                let wanted = normalize(&a.title);
                let mut s: Vec<(i32, String)> = res["results"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(20)
                    .map(|v| {
                        let name = v["title"].as_str().or(v["name"].as_str()).unwrap_or("?");
                        (
                            score(v, &wanted, year, a.kind),
                            format!(
                                "{name} ({:?}, pop {:.1})",
                                year_of(v),
                                v["popularity"].as_f64().unwrap_or(0.0)
                            ),
                        )
                    })
                    .collect();
                s.sort_by_key(|(x, _)| std::cmp::Reverse(*x));
                eprintln!(
                    "    try {} \"{}\" {:?} {} :",
                    a.kind, a.title, a.year, a.language
                );
                for (sc, name) in s.iter().take(5) {
                    eprintln!("        {sc:>4}  {name}");
                }
            }
        }
    }
}
