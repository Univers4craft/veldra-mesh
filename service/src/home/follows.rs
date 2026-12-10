//! Series tracking ("Series tracking" app of the home page): at each
//! new episode of a followed series that arrives in the catalogue, the user
//! is notified, and the episode downloads by itself if they asked, in
//! the chosen quality.
//!
//! Kept in `suivis.json`. On adding, the episodes already in the catalogue are
//! marked as seen: only the following ones trigger anything.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use super::episodes;
use super::show::Show;
use crate::catalogue::{Catalogue, WorkListing};
use crate::import::text::now;

/// TMDB listing re-read every day for an ongoing series (next episode),
/// every week otherwise, and one hour after a failure.
const SHOW_RUNNING_EVERY: u64 = 86_400;
const SHOW_EVERY: u64 = 7 * 86_400;
const SHOW_RETRY: u64 = 3600;
pub const MAX_FOLLOWS: usize = 200;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Follow {
    /// "tv:1403".
    pub work: String,
    pub title: String,
    /// Listing that gives the poster.
    #[serde(default)]
    pub cover: Option<String>,
    /// "", "720p", "1080p" or "2160p".
    #[serde(default)]
    pub quality: String,
    /// Download the new episodes by itself.
    #[serde(default)]
    pub auto: bool,
    pub since: u64,
    /// Listings already seen (to notify only once).
    #[serde(default)]
    pub seen: BTreeSet<String>,
    /// Episodes already announced or started ("S01E02", "S02").
    #[serde(default)]
    pub got: BTreeSet<String>,
    /// New episodes not yet viewed in the app.
    #[serde(default)]
    pub fresh: u32,
    /// Episodes per season according to TMDB.
    #[serde(default)]
    pub seasons: BTreeMap<u16, u16>,
    #[serde(default)]
    pub seasons_at: u64,
    /// TMDB listing of the series (summary, status, next episode…).
    #[serde(default)]
    pub show: Option<Show>,
}

/// What the pass found: to notify, and to download.
#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub notices: Vec<(String, String, String)>,
    pub downloads: Vec<String>,
}

pub struct Follows {
    list: Mutex<Vec<Follow>>,
    file: Option<PathBuf>,
}

impl Follows {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            list: Mutex::new(list),
            file: Some(file),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Follow>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, list: &[Follow]) {
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_vec(list)) {
            super::write_file(file, &json);
        }
    }

    pub fn all(&self) -> Vec<Follow> {
        self.lock().clone()
    }

    pub fn is_followed(&self, work: &str) -> bool {
        self.lock().iter().any(|f| f.work == work)
    }

    /// Follows a series; the episodes already in the catalogue count as seen.
    pub fn add(&self, work: &str, title: &str, cat: &Catalogue) -> Result<(), String> {
        if !work.starts_with("tv:") || !crate::catalogue::is_valid_work(work) {
            return Err("Seules les séries reconnues sur TMDB peuvent être suivies.".into());
        }
        let listings = cat.work_listings(work).map_err(|e| e.to_string())?;
        let mut list = self.lock();
        if list.iter().any(|f| f.work == work) {
            return Ok(());
        }
        if list.len() >= MAX_FOLLOWS {
            return Err("Trop de séries suivies.".into());
        }
        let title = title.trim().chars().take(200).collect::<String>();
        let title = if title.is_empty() {
            listings
                .first()
                .map(|f| f.title.clone())
                .unwrap_or_default()
        } else {
            title
        };
        list.push(Follow {
            work: work.to_owned(),
            title,
            cover: cat.work_cover(work).ok().flatten(),
            since: now(),
            seen: listings.iter().map(|f| f.id.clone()).collect(),
            ..Default::default()
        });
        self.save(&list);
        Ok(())
    }

    pub fn remove(&self, work: &str) {
        let mut list = self.lock();
        list.retain(|f| f.work != work);
        self.save(&list);
    }

    pub fn configure(&self, work: &str, quality: &str, auto: bool) -> Result<(), String> {
        if !episodes::QUALITIES.contains(&quality) {
            return Err("Qualité inconnue.".into());
        }
        let mut list = self.lock();
        let f = list
            .iter_mut()
            .find(|f| f.work == work)
            .ok_or("Série non suivie.")?;
        f.quality = quality.to_owned();
        f.auto = auto;
        self.save(&list);
        Ok(())
    }

    /// The user has looked at the app: the new items are no longer "new".
    pub fn clear_fresh(&self) {
        let mut list = self.lock();
        list.iter_mut().for_each(|f| f.fresh = 0);
        self.save(&list);
    }

    /// Series whose TMDB listing is to be re-read.
    pub fn needing_show(&self) -> Vec<String> {
        let at = now();
        self.lock()
            .iter()
            .filter(|f| {
                let every = match &f.show {
                    None => SHOW_RETRY,
                    Some(s) if s.is_running() => SHOW_RUNNING_EVERY,
                    Some(_) => SHOW_EVERY,
                };
                at.saturating_sub(f.seasons_at) > every
            })
            .map(|f| f.work.clone())
            .collect()
    }

    /// Stores the TMDB listing read (`None`: TMDB did not answer, the old one is kept).
    pub fn set_show(&self, work: &str, show: Option<Show>) {
        let mut list = self.lock();
        if let Some(f) = list.iter_mut().find(|f| f.work == work) {
            if let Some(show) = show {
                let seasons: BTreeMap<u16, u16> = show
                    .seasons
                    .iter()
                    .map(|s| (s.number, s.episodes))
                    .collect();
                if !seasons.is_empty() {
                    f.seasons = seasons;
                }
                f.show = Some(show);
            }
            f.seasons_at = now();
        }
        self.save(&list);
    }

    /// Looks for the new episodes of each followed series.
    pub fn check(&self, cat: &Catalogue) -> Found {
        let works: Vec<String> = self.lock().iter().map(|f| f.work.clone()).collect();
        let mut by_work = BTreeMap::new();
        for work in works {
            if let Ok(listings) = cat.work_listings(&work) {
                by_work.insert(work, listings);
            }
        }
        let mut list = self.lock();
        let mut found = Found::default();
        for f in list.iter_mut() {
            if let Some(listings) = by_work.get(&f.work) {
                news(f, listings, &mut found);
            }
        }
        if !found.notices.is_empty() || !by_work.is_empty() {
            self.save(&list);
        }
        found
    }
}

/// New episodes of a series, oldest first.
fn news(f: &mut Follow, listings: &[WorkListing], found: &mut Found) {
    for listing in listings.iter().rev() {
        if !f.seen.insert(listing.id.clone()) {
            continue;
        }
        if f.cover.is_none() && listing.has_image {
            f.cover = Some(listing.id.clone());
        }
        let Some(key) = episodes::key_of(&listing.name) else {
            continue;
        };
        if f.got.contains(&key) || !episodes::matches_quality(&listing.name, &f.quality) {
            continue;
        }
        f.got.insert(key.clone());
        f.fresh += 1;
        found
            .notices
            .push((f.title.clone(), key, listing.id.clone()));
        if f.auto {
            found.downloads.push(listing.id.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listing(id: &str, name: &str) -> WorkListing {
        WorkListing {
            id: id.into(),
            title: "Lupin".into(),
            name: name.into(),
            published_at: 0,
            size_bytes: 0,
            has_image: false,
        }
    }

    #[test]
    fn new_episode_notified_once() {
        let mut f = Follow {
            work: "tv:96677".into(),
            title: "Lupin".into(),
            quality: "1080p".into(),
            auto: true,
            seen: ["a".to_owned()].into_iter().collect(),
            ..Default::default()
        };
        let mut found = Found::default();
        let listings = [
            listing("d", "lupin.s03e02.1080p"),
            listing("c", "lupin.s03e01.720p"),
            listing("b", "lupin.s03e01.1080p"),
            listing("a", "lupin.s02e10.1080p"),
        ];
        news(&mut f, &listings, &mut found);
        assert_eq!(found.downloads, ["b", "d"]);
        assert_eq!(found.notices[0].1, "S03E01");
        assert_eq!(f.fresh, 2);
        // Another version of the same episode: nothing more.
        let mut again = Found::default();
        news(
            &mut f,
            &[listing("e", "lupin.s03e01.1080p.multi")],
            &mut again,
        );
        assert_eq!(again, Found::default());
    }
}
