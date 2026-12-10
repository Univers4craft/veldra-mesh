//! Automatically completes movies and series without poster or summary,
//! thanks to TMDB (if the user has saved their key). The user's shares
//! come first, then listings without any info.
//!
//! The pass runs shortly after startup, after each import or
//! new share, when the key is saved, then every hour.
//! A listing that was not found is retried after 30 days, or as soon as the
//! search version changes. Listings of this PC get the info
//! in their signed listing; those of other publishers, a signed complement
//! (see `veldra_core::complement`) passed on to peers.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use futures::StreamExt;
use tokio::sync::Notify;
use veldra_core::complement::{Complement, ComplementBody, COMPLEMENT_VERSION};
use veldra_core::listing::{ListingBody, MAX_DESCRIPTION, MAX_TAG, MAX_TAGS, MAX_TITLE};
use veldra_core::Identity;

use crate::catalogue::{source_key, Catalogue, Todo};
use crate::import::text::{clip, now};
use crate::shares::Shares;
use crate::tmdb::{Found, Tmdb};

const FIRST_PASS_AFTER: Duration = Duration::from_secs(20);
/// Without a new listing, a safety pass (arriving listings
/// restart the search by themselves, see `arrivals`).
const PASS_EVERY: Duration = Duration::from_secs(20 * 60);
const BATCH: u32 = 50;
/// TMDB searches run at the same time.
const PARALLEL: usize = 6;
/// After a failed pass (TMDB unreachable), retry without waiting for the hour.
const RETRY_SOON: Duration = Duration::from_secs(120);
/// Search version: when it changes, all listings without
/// info are searched again.
/// 5: namesakes told apart (seasons, date), names better parsed.
const ALGO_VERSION: u32 = 5;
/// Version from which an already completed folder listing is
/// no longer rechecked: 5 does not change the unique results already found.
const RECHECK_VERSION: u32 = 4;
/// Name of this source in the Scan tab.
pub const SCAN_ID: &str = "tmdb";
/// A listing that was not found is retried after this delay.
const RETRY_AFTER: Duration = Duration::from_secs(30 * 24 * 3600);

pub fn start(
    rt: &tokio::runtime::Handle,
    catalogue: Arc<Mutex<Catalogue>>,
    shares: Shares,
    share_key: Identity,
    wake: Arc<Notify>,
) {
    let share_key = Arc::new(share_key);
    rt.spawn(async move {
        tokio::time::sleep(FIRST_PASS_AFTER).await;
        loop {
            crate::disk_sleep::wait_session().await;
            let busy = crate::disk_sleep::busy();
            let began = now();
            let result = pass(&catalogue, &shares, &share_key).await;
            if let Err(e) = &result {
                eprintln!("TMDB: {e:#}");
            }
            crate::rescan::pass_done(&catalogue, crate::rescan::Pass::Tmdb, began, result.is_ok());
            let next = if result.is_err() {
                RETRY_SOON
            } else {
                PASS_EVERY
            };
            crate::scan::end(SCAN_ID, result.err().map(|e| format!("{e:#}")));
            drop(busy);
            crate::arrivals::wait(next, &wake, &crate::arrivals::TMDB).await;
        }
    });
}

async fn pass(
    catalogue: &Arc<Mutex<Catalogue>>,
    shares: &Shares,
    share_key: &Identity,
) -> anyhow::Result<()> {
    let tmdb = tokio::task::spawn_blocking(Tmdb::from_keychain).await?;
    crate::scan::begin(SCAN_ID, tmdb.is_some());
    let Some(tmdb) = tmdb else {
        return Ok(());
    };
    for (share, state) in shares.needing_info() {
        let title = if share.title.is_empty() {
            crate::shares::folder_name(&share.path)
        } else {
            share.title.clone()
        };
        let category = veldra_core::listing::Category::parse(&share.category)
            .unwrap_or(veldra_core::listing::Category::Other);
        // Work chosen by hand (answer to a request): no search.
        let found = match veldra_core::sources::parse_tmdb_work(&share.tmdb) {
            Some((kind, id)) => tmdb.details(kind, id).await.map(Some),
            None => tmdb.lookup(category, &title, None).await,
        };
        // TMDB unreachable: this share will be picked up again on the next pass.
        if let Ok(found) = found {
            shares.set_info(&state.path, found);
        }
    }
    let before = lock(catalogue)?.count_missing_info()?;
    for todo in [Todo::Folders, Todo::Imports, Todo::Peers] {
        enrich_listings(catalogue, &tmdb, share_key, todo).await?;
    }
    recheck_folders(catalogue, &tmdb, share_key).await?;
    let after = lock(catalogue)?.count_missing_info()?;
    if before != after {
        eprintln!("TMDB: movies and series without info {before} → {after}");
    }
    Ok(())
}

fn lock(catalogue: &Mutex<Catalogue>) -> anyhow::Result<std::sync::MutexGuard<'_, Catalogue>> {
    catalogue
        .lock()
        .map_err(|_| anyhow::anyhow!("catalogue verrouillé"))
}

async fn enrich_listings(
    catalogue: &Arc<Mutex<Catalogue>>,
    tmdb: &Tmdb,
    key: &Identity,
    todo: Todo,
) -> anyhow::Result<()> {
    let mine = key.public_key_hex();
    loop {
        let retry_before = now().saturating_sub(RETRY_AFTER.as_secs());
        let list = lock(catalogue)?.missing_info(todo, BATCH, ALGO_VERSION, retry_before)?;
        if list.is_empty() {
            return Ok(());
        }
        // Several searches at a time (the rate is still set by `Tmdb`);
        // writes, on the other hand, happen one by one.
        let lookups = futures::stream::iter(list.into_iter().filter_map(|(listing, origin)| {
            let source = source_key(&listing)?;
            Some(async move {
                let b = &listing.body;
                // The .torrent name keeps the season marks, the year and
                // the file type, which the cleaned title lost.
                let raw = b.details.get("torrent").unwrap_or(&b.title);
                crate::scan::item(SCAN_ID, b.category.as_str(), &b.title);
                let found = tmdb.lookup(b.category, raw, b.year).await;
                (listing, origin, source, found)
            })
        }))
        .buffer_unordered(PARALLEL)
        .collect::<Vec<_>>()
        .await;
        let mut failed = 0;
        let total = lookups.len();
        for (listing, origin, source, found) in lookups {
            // TMDB unreachable for this listing: it will be picked up again on the
            // next pass, the others continue.
            let Ok(found) = found else {
                failed += 1;
                continue;
            };
            let b = &listing.body;
            let cat = lock(catalogue)?;
            if let Some(found) = found {
                crate::scan::updated(SCAN_ID, b.category.as_str());
                if b.publisher == mine {
                    // Publication from this PC: the info goes into the signed
                    // listing, passed on as is to peers.
                    let mut body = listing.body.clone();
                    apply(&mut body, &found);
                    if let Ok(signed) = body.sign(key) {
                        let _ = cat.insert(&signed, &origin);
                    }
                } else if let Some(c) = complement(&listing.id(), &found, &mine, key) {
                    // Listing from someone else: separate signed complement.
                    let _ = cat.insert_complement(&c);
                }
            }
            cat.mark_tried(&source, now(), ALGO_VERSION)?;
        }
        // The whole batch failed: TMDB no longer responds, we will retry soon.
        if total > 0 && failed == total {
            anyhow::bail!("TMDB ne répond pas");
        }
    }
}

/// Rechecks folder listings completed by an old version of the
/// search: if the work found today differs (or is no longer
/// found), the TMDB info wrongly set is removed and replaced.
async fn recheck_folders(
    catalogue: &Arc<Mutex<Catalogue>>,
    tmdb: &Tmdb,
    key: &Identity,
) -> anyhow::Result<()> {
    let mine = key.public_key_hex();
    loop {
        let list = lock(catalogue)?.enriched_folder_listings(&mine, BATCH, RECHECK_VERSION)?;
        if list.is_empty() {
            return Ok(());
        }
        for (listing, origin) in list {
            let Some(source) = source_key(&listing) else {
                continue;
            };
            let b = &listing.body;
            let raw = b.details.get("torrent").unwrap_or(&b.title).clone();
            let old: u64 = b
                .external_ids
                .get("tmdb")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let Ok(found) = tmdb.lookup(b.category, &raw, None).await else {
                continue;
            };
            let cat = lock(catalogue)?;
            if found.as_ref().map_or(true, |f| f.id != old) {
                let mut body = strip_tmdb(listing.body.clone(), &raw);
                if let Some(found) = &found {
                    apply(&mut body, found);
                }
                if let Ok(signed) = body.sign(key) {
                    let _ = cat.insert(&signed, &origin);
                }
            }
            cat.mark_tried(&source, now(), ALGO_VERSION)?;
        }
    }
}

/// Removes from a .torrent folder listing everything TMDB added to it
/// (these listings have neither summary nor poster to begin with).
fn strip_tmdb(mut body: ListingBody, raw: &str) -> ListingBody {
    body.description.clear();
    body.image_hex = None;
    body.year = crate::release_name::parse(raw).year;
    for key in ["genres", "duree", "titre_original", "langue_originale"] {
        body.details.remove(key);
    }
    body.external_ids.remove("tmdb");
    body
}

/// Publishable complement for the listing `fiche_id` of another publisher.
fn complement(
    listing_id: &str,
    found: &Found,
    publisher: &str,
    key: &Identity,
) -> Option<Complement> {
    ComplementBody {
        version: COMPLEMENT_VERSION,
        listing: listing_id.to_owned(),
        tmdb: found.id,
        kind: found.kind.to_owned(),
        original_title: clip(&found.original_title, MAX_TITLE),
        original_language: found.original_language.chars().take(8).collect(),
        year: found.year,
        genres: found
            .genres
            .iter()
            .take(MAX_TAGS)
            .map(|g| clip(g, MAX_TAG))
            .collect(),
        runtime: found.runtime,
        overview: clip(&found.overview, MAX_DESCRIPTION),
        image_hex: found.poster.as_deref().map(hex::encode),
        publisher: publisher.to_owned(),
        published_at: now(),
    }
    .sign(key)
    .ok()
}

/// Adds to a listing, for display, what a complement provides.
pub fn apply_complement(body: &mut ListingBody, c: &ComplementBody) {
    let found = Found {
        id: c.tmdb,
        kind: if c.kind == "tv" { "tv" } else { "movie" },
        original_title: c.original_title.clone(),
        original_language: c.original_language.clone(),
        overview: c.overview.clone(),
        year: c.year,
        genres: c.genres.clone(),
        runtime: c.runtime,
        poster: c.image_hex.as_deref().and_then(|h| hex::decode(h).ok()),
    };
    apply(body, &found);
}

/// Adds to a listing what it is missing, without overwriting anything.
pub fn apply(body: &mut ListingBody, found: &Found) {
    if body.description.trim().is_empty() && !found.overview.is_empty() {
        body.description = clip(&found.overview, MAX_DESCRIPTION);
    }
    if body.image_hex.is_none() {
        body.image_hex = found.poster.as_deref().map(hex::encode);
    }
    if body.year.is_none() {
        body.year = found.year;
    }
    if !found.genres.is_empty() {
        body.details
            .entry("genres".into())
            .or_insert_with(|| found.genres.join(", "));
    }
    if let Some(minutes) = found.runtime {
        body.details
            .entry("duree".into())
            .or_insert_with(|| format!("{minutes} min"));
    }
    if !found.original_title.is_empty()
        && found.original_title.trim().to_lowercase() != body.title.trim().to_lowercase()
    {
        body.details
            .entry("titre_original".into())
            .or_insert_with(|| clip(&found.original_title, 200));
    }
    if !found.original_language.is_empty() {
        body.details
            .entry("langue_originale".into())
            .or_insert_with(|| found.original_language.chars().take(8).collect());
    }
    if found.id > 0 {
        body.external_ids
            .entry("tmdb".into())
            .or_insert_with(|| found.id.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_without_overwriting() {
        let mut body = ListingBody {
            version: veldra_core::listing::FORMAT_VERSION,
            category: veldra_core::listing::Category::Film,
            title: "Film".into(),
            year: None,
            description: "Déjà là.".into(),
            tags: Vec::new(),
            details: Default::default(),
            external_ids: [("archive_org".to_owned(), "film".to_owned())].into(),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: String::new(),
            publisher_name: String::new(),
            published_at: 1,
        };
        let first_id = body.external_ids.keys().next().cloned();
        let found = Found {
            id: 42,
            overview: "Résumé TMDB".into(),
            year: Some(1999),
            genres: vec!["Comédie".into()],
            runtime: Some(90),
            poster: Some(vec![0xff, 0xd8, 0xff]),
            ..Found::default()
        };
        apply(&mut body, &found);
        assert_eq!(body.description, "Déjà là.");
        assert_eq!(body.image_hex.as_deref(), Some("ffd8ff"));
        assert_eq!(body.external_ids["tmdb"], "42");
        // The source key (first identifier) does not change.
        assert_eq!(body.external_ids.keys().next().cloned(), first_id);
    }

    #[test]
    fn tmdb_info_removed_from_folder_listing() {
        let mut body = ListingBody {
            version: veldra_core::listing::FORMAT_VERSION,
            category: veldra_core::listing::Category::Film,
            title: "Mercy".into(),
            year: Some(1995),
            description: "Mauvais résumé.".into(),
            tags: vec!["dossier".into()],
            details: [
                ("genres".to_owned(), "Drame".to_owned()),
                ("codec".to_owned(), "H.265".to_owned()),
            ]
            .into(),
            external_ids: [
                ("dossier".to_owned(), "a".repeat(40)),
                ("tmdb".to_owned(), "18395".to_owned()),
            ]
            .into(),
            size_bytes: 1,
            magnet: None,
            image_hex: Some("ffd8ff".into()),
            licence: String::new(),
            publisher: String::new(),
            publisher_name: String::new(),
            published_at: 1,
        };
        body = strip_tmdb(body, "Mercy.2026.MULTi.VF2.1080p.WEB-DL.H265-Slay3R.mkv");
        assert_eq!(body.year, Some(2026));
        assert!(body.description.is_empty() && body.image_hex.is_none());
        assert!(!body.details.contains_key("genres"));
        assert_eq!(body.details["codec"], "H.265");
        assert!(!body.external_ids.contains_key("tmdb"));
        assert!(body.external_ids.contains_key("dossier"));
    }
}
