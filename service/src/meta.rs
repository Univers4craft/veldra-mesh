//! Info sources other than TMDB, so that each category has its
//! poster and summary:
//! - music: MusicBrainz, Cover Art Archive, TheAudioDB, Deezer, iTunes;
//! - books: Google Books (optional key), Open Library;
//! - software: Wikidata, Chocolatey, Flathub;
//! - documents: press on Wikidata, otherwise the book sources;
//! - games: IGDB (the user's Twitch keys, if saved), Steam;
//! - series and anime that TMDB did not find: TVmaze and AniList (no key).
//!
//! Each source has its own pace and sets itself aside if it refuses (`pace`).
//!
//! Only the listings of this PC are completed (they are re-signed and
//! thus go back out to peers). As with TMDB, a listing that was not found
//! is retried after 30 days or when the search version changes.
//! Only the title of the work goes to these services.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use veldra_core::listing::{Category, ListingBody, MAX_DESCRIPTION, MAX_IMAGE_BYTES};
use veldra_core::Identity;

use crate::catalogue::{source_key, Catalogue, META_TRIED_PREFIX};
use crate::import::text::{clip, now};

mod audiodb;
mod books;
mod chain;
mod deezer;
mod game_name;
pub mod games;
mod google_books;
mod itunes;
#[cfg(test)]
mod live_diag;
mod music;
mod music_name;
mod pace;
mod press;
mod reclassify;
pub use reclassify::TRIED_PREFIX as CLASS_TRIED_PREFIX;
mod series;
mod software;
mod sources;
mod steam;
mod stores;
mod wikidata;

const FIRST_PASS_AFTER: Duration = Duration::from_secs(90);
/// Without a new listing, a safety pass (see `arrivals`).
const PASS_EVERY: Duration = Duration::from_secs(20 * 60);
/// After a failed pass (sources unreachable), retry soon.
const RETRY_SOON: Duration = Duration::from_secs(120);
const BATCH: u32 = 40;
/// Version 3: several sources per category (Deezer, TheAudioDB, iTunes,
/// Google Books, Chocolatey, Flathub, press on Wikidata), all
/// incomplete listings are retried.
const VERSION: u32 = 3;
/// Games: version 4, the Steam shop completes IGDB (or replaces it).
const GAMES_VERSION: u32 = 4;
const RETRY_AFTER: Duration = Duration::from_secs(30 * 24 * 3600);
/// Names of these sources in the Scan tab.
pub const SCAN_IDS: [&str; 5] = ["musicbrainz", "openlibrary", "tvmaze", "igdb", "wikidata"];

fn scan_id(category: Category) -> Option<&'static str> {
    match category {
        Category::Music => Some("musicbrainz"),
        Category::Book => Some("openlibrary"),
        Category::Game => Some("igdb"),
        Category::Software | Category::Document => Some("wikidata"),
        Category::Series | Category::Film => Some("tvmaze"),
        _ => None,
    }
}

/// What a source found.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Info {
    /// Identifier at the source: ("musicbrainz", "...").
    pub id: (&'static str, String),
    pub title: String,
    pub overview: String,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    /// Artist, author or studio.
    pub creator: Option<(&'static str, String)>,
    pub image_url: Option<String>,
}

pub struct Client {
    http: reqwest::Client,
}

impl Client {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            http: crate::vpn::client()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!(
                    "VeldraMesh/",
                    env!("CARGO_PKG_VERSION"),
                    " (logiciel libre de partage pair a pair)"
                ))
                .build()?,
        })
    }

    async fn json(&self, request: reqwest::RequestBuilder) -> anyhow::Result<serde_json::Value> {
        let response = request.send().await.map_err(|e| e.without_url())?;
        busy(&response).await?;
        Ok(response
            .error_for_status()
            .map_err(|e| e.without_url())?
            .json()
            .await
            .map_err(|e| e.without_url())?)
    }

    /// Like `json`, but a refused request (4xx other than 429: title
    /// the source cannot parse) counts as "nothing found".
    async fn json_or_none(
        &self,
        request: reqwest::RequestBuilder,
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let response = request.send().await.map_err(|e| e.without_url())?;
        busy(&response).await?;
        if response.status().is_client_error() {
            return Ok(None);
        }
        Ok(Some(
            response
                .error_for_status()
                .map_err(|e| e.without_url())?
                .json()
                .await
                .map_err(|e| e.without_url())?,
        ))
    }

    async fn text(&self, request: reqwest::RequestBuilder) -> anyhow::Result<String> {
        let response = request.send().await.map_err(|e| e.without_url())?;
        busy(&response).await?;
        Ok(response
            .error_for_status()
            .map_err(|e| e.without_url())?
            .text()
            .await
            .map_err(|e| e.without_url())?)
    }

    async fn image(&self, url: &str) -> Option<Vec<u8>> {
        if !url.starts_with("https://") {
            return None;
        }
        let response = self
            .http
            .get(url)
            .send()
            .await
            .ok()?
            .error_for_status()
            .ok()?;
        let is_image = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("image/"));
        let bytes = response.bytes().await.ok()?;
        (is_image && bytes.len() <= MAX_IMAGE_BYTES && shown(&bytes)).then(|| bytes.to_vec())
    }
}

/// Saturated source (429, or 503 at MusicBrainz): we wait as long as it
/// asks (Retry-After, 5 to 30 s) before returning the error, so that the
/// next request does not immediately hit the same refusal.
async fn busy(response: &reqwest::Response) -> anyhow::Result<()> {
    let status = response.status();
    if status != reqwest::StatusCode::TOO_MANY_REQUESTS
        && status != reqwest::StatusCode::SERVICE_UNAVAILABLE
    {
        return Ok(());
    }
    let wait = response
        .headers()
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok()?.trim().parse::<u64>().ok())
        .unwrap_or(10)
        .clamp(5, 30);
    tokio::time::sleep(Duration::from_secs(wait)).await;
    anyhow::bail!("trop de requêtes")
}

/// Formats the catalogue can display (JPEG, PNG, WebP): an SVG
/// or ICO icon would be kept without ever being displayed, and would prevent
/// another source from providing a real image.
fn shown(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff])
        || bytes.starts_with(&[0x89, b'P', b'N', b'G'])
        || (bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP"))
}

pub fn start(
    rt: &tokio::runtime::Handle,
    catalogue: Arc<Mutex<Catalogue>>,
    key: Identity,
    wake: Arc<tokio::sync::Notify>,
) {
    crate::rescan::set_mine(key.public_key_hex());
    let key = Arc::new(key);
    rt.spawn(async move {
        let _ = tokio::time::timeout(FIRST_PASS_AFTER, wake.notified()).await;
        loop {
            crate::disk_sleep::wait_session().await;
            let busy = crate::disk_sleep::busy();
            let began = now();
            let result = pass(&catalogue, &key).await;
            if let Err(e) = &result {
                eprintln!("info (other sources): {e:#}");
            }
            crate::rescan::pass_done(&catalogue, crate::rescan::Pass::Meta, began, result.is_ok());
            let next = if result.is_err() {
                RETRY_SOON
            } else {
                PASS_EVERY
            };
            let error = result.err().map(|e| format!("{e:#}"));
            for id in SCAN_IDS {
                crate::scan::end(id, error.clone());
            }
            drop(busy);
            crate::arrivals::wait(next, &wake, &crate::arrivals::META).await;
        }
    });
}

async fn pass(catalogue: &Arc<Mutex<Catalogue>>, key: &Identity) -> anyhow::Result<()> {
    let client = Client::new()?;
    for pace in all_paces() {
        pace.reset();
    }
    let igdb = games::Igdb::from_keychain(&client).await;
    for id in SCAN_IDS {
        crate::scan::begin(id, true);
    }
    // "Other" first: a sorted listing then goes through its own source.
    match reclassify::pass(catalogue, key, &client, igdb.as_ref()).await {
        Ok(n) if n > 0 => eprintln!("\"Other\" category: {n} listings sorted"),
        Err(e) => eprintln!("\"Other\" category: {e:#}"),
        _ => {}
    }
    let mut sources = sources::Sources::new(&client, igdb.as_ref()).await;
    let mine = key.public_key_hex();
    let mut completed = 0;
    loop {
        let retry_before = now().saturating_sub(RETRY_AFTER.as_secs());
        // Games always have a source (Steam), IGDB keys or not.
        let list =
            lock(catalogue)?.missing_meta(BATCH, VERSION, GAMES_VERSION, retry_before, true)?;
        if list.is_empty() {
            break;
        }
        let (total, mut failed) = (list.len(), 0);
        for (listing, origin) in list {
            let Some(source) = source_key(&listing) else {
                continue;
            };
            let b = &listing.body;
            let raw = b.details.get("torrent").unwrap_or(&b.title).clone();
            let scan_id = scan_id(b.category);
            if let Some(id) = scan_id {
                crate::scan::item(id, b.category.as_str(), &b.title);
            }
            // Service unreachable: we will retry on the next pass.
            let Ok(found) = sources.lookup(b.category, &raw).await else {
                failed += 1;
                continue;
            };
            let mut image = None;
            if b.image_hex.is_none() {
                for url in found.infos.iter().filter_map(|i| i.image_url.as_deref()) {
                    image = client.image(url).await;
                    if image.is_some() {
                        break;
                    }
                }
            }
            let cat = lock(catalogue)?;
            if !found.infos.is_empty() && b.publisher == mine {
                let mut body = listing.body.clone();
                if let Some(category) = found.move_to {
                    body.category = category;
                }
                for info in &found.infos {
                    apply(&mut body, info, image.take());
                }
                // Games: the official name replaces the torrent name
                // ("TEKKEN.8-Mephisto" → "Tekken 8").
                let official = found.infos[0].title.trim();
                if body.category == Category::Game && !official.is_empty() {
                    body.title = clip(official, 200);
                }
                if body != listing.body {
                    if let Ok(signed) = body.sign(key) {
                        let ok = cat.insert(&signed, &origin).is_ok();
                        completed += usize::from(ok);
                        if let (true, Some(id)) = (ok, scan_id) {
                            crate::scan::updated(id, b.category.as_str());
                        }
                    }
                }
            }
            let version = if b.category == Category::Game {
                GAMES_VERSION
            } else {
                VERSION
            };
            cat.mark_tried(&format!("{META_TRIED_PREFIX}{source}"), now(), version)?;
        }
        // Nothing answered: the same listings would come straight back, in a
        // loop. We stop here, the next pass will pick them up.
        if failed == total {
            anyhow::bail!("sources d'infos injoignables");
        }
    }
    if completed > 0 {
        eprintln!("info (other sources): {completed} listings completed");
    }
    Ok(())
}

/// Paces of all sources, reset at each pass.
fn all_paces() -> [&'static pace::Pace; 10] {
    [
        &music::PACE,
        &deezer::PACE,
        &itunes::PACE,
        &audiodb::PACE,
        &books::PACE,
        &google_books::PACE,
        &wikidata::PACE,
        &stores::CHOCO_PACE,
        &stores::FLATHUB_PACE,
        &steam::PACE,
    ]
}

fn lock(catalogue: &Mutex<Catalogue>) -> anyhow::Result<std::sync::MutexGuard<'_, Catalogue>> {
    catalogue
        .lock()
        .map_err(|_| anyhow::anyhow!("catalogue verrouillé"))
}

/// Adds to a listing what it is missing, without overwriting anything.
pub fn apply(body: &mut ListingBody, found: &Info, image: Option<Vec<u8>>) {
    if body.description.trim().is_empty() && !found.overview.trim().is_empty() {
        body.description = clip(&strip_html(&found.overview), MAX_DESCRIPTION);
    }
    if body.image_hex.is_none() {
        body.image_hex = image.map(hex::encode);
    }
    if body.year.is_none() {
        body.year = found.year;
    }
    if !found.genres.is_empty() {
        body.details
            .entry("genres".into())
            .or_insert_with(|| clip(&found.genres.join(", "), 200));
    }
    if let Some((role, name)) = &found.creator {
        body.details
            .entry((*role).into())
            .or_insert_with(|| clip(name, 200));
    }
    let (source, id) = &found.id;
    if !id.is_empty() {
        body.external_ids
            .entry((*source).into())
            .or_insert_with(|| clip(id, 100));
    }
}

/// Plain text of an HTML summary (TVmaze, AniList).
fn strip_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_tag = false;
    for c in text.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Words of a title, lowercase, without accents or punctuation.
fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded
        .split_whitespace()
        .filter(|w| !matches!(*w, "the" | "a" | "le" | "la" | "les" | "l" | "of" | "de"))
        .map(str::to_owned)
        .collect()
}

/// Share of the words of the found title present in the search, and
/// vice versa: 1.0 when both titles have the same words.
pub fn similarity(query: &str, found: &str) -> f64 {
    let (q, f) = (words(query), words(found));
    if q.is_empty() || f.is_empty() {
        return 0.0;
    }
    let in_q = f.iter().filter(|w| q.contains(w)).count() as f64 / f.len() as f64;
    let in_f = q.iter().filter(|w| f.contains(w)).count() as f64 / q.len() as f64;
    in_q.min(in_f)
}

/// Title to search for: cleaned release name (without quality, group...).
fn clean(raw: &str) -> crate::release_name::Release {
    crate::release_name::parse(raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_titles() {
        assert!(similarity("Prison School", "Prison School") > 0.99);
        assert!(similarity("Asterix le Gaulois", "Astérix le Gaulois") > 0.99);
        assert!(similarity("Polaris", "Polaris Tour") < 0.6);
        assert_eq!(similarity("", "x"), 0.0);
        assert_eq!(
            strip_html("<p>Un <b>lycée</b> &amp; ses élèves</p>"),
            "Un lycée & ses élèves"
        );
    }

    #[test]
    fn fills_in_without_overwriting() {
        let mut body = ListingBody {
            version: veldra_core::listing::FORMAT_VERSION,
            category: Category::Music,
            title: "Polaris".into(),
            year: None,
            description: "Déjà là".into(),
            tags: Vec::new(),
            details: Default::default(),
            external_ids: [("dossier".to_owned(), "a".repeat(40))].into(),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: String::new(),
            publisher_name: String::new(),
            published_at: 1,
        };
        let info = Info {
            id: ("musicbrainz", "abc".into()),
            overview: "Autre".into(),
            year: Some(2003),
            creator: Some(("artiste", "Emilie Simon".into())),
            ..Info::default()
        };
        apply(&mut body, &info, Some(vec![1, 2]));
        assert_eq!(body.description, "Déjà là");
        assert_eq!(body.image_hex.as_deref(), Some("0102"));
        assert_eq!(body.details["artiste"], "Emilie Simon");
        assert_eq!(body.external_ids["musicbrainz"], "abc");
    }
}
