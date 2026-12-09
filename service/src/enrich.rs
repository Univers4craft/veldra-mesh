//! Complète automatiquement les films et séries sans affiche ni résumé,
//! grâce à TMDB (si l'utilisateur a enregistré sa clé). Les partages de
//! l'utilisateur passent en premier, puis les fiches sans aucune info.
//!
//! Le passage se fait peu après le démarrage, après chaque import ou
//! nouveau partage, quand la clé est enregistrée, puis toutes les heures.
//! Une fiche non trouvée est retentée après 30 jours, ou dès que la
//! version de la recherche change. Les fiches de ce PC reçoivent les infos
//! dans leur fiche signée ; celles des autres éditeurs, un complément signé
//! (voir `veldra_core::complement`) transmis aux pairs.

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
/// Sans nouvelle fiche, un passage de sécurité (les fiches qui arrivent
/// relancent la recherche d'elles-mêmes, voir `arrivals`).
const PASS_EVERY: Duration = Duration::from_secs(20 * 60);
const BATCH: u32 = 50;
/// Recherches TMDB menées en même temps.
const PARALLEL: usize = 6;
/// Après un passage raté (TMDB injoignable), nouvel essai sans attendre l'heure.
const RETRY_SOON: Duration = Duration::from_secs(120);
/// Version de la recherche : quand elle change, toutes les fiches sans
/// infos sont cherchées à nouveau.
/// 5 : homonymes départagés (saisons, date), noms mieux lus.
const ALGO_VERSION: u32 = 5;
/// Version à partir de laquelle une fiche de dossier déjà complétée n'est
/// plus revérifiée : la 5 ne change pas les résultats uniques déjà trouvés.
const RECHECK_VERSION: u32 = 4;
/// Nom de cette source dans l'onglet Scan.
pub const SCAN_ID: &str = "tmdb";
/// Une fiche non trouvée est retentée après ce délai.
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
                eprintln!("TMDB : {e:#}");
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
        // Œuvre choisie à la main (réponse à une demande) : pas de recherche.
        let found = match veldra_core::sources::parse_tmdb_work(&share.tmdb) {
            Some((kind, id)) => tmdb.details(kind, id).await.map(Some),
            None => tmdb.lookup(category, &title, None).await,
        };
        // TMDB injoignable : ce partage sera repris au prochain passage.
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
        eprintln!("TMDB : films et séries sans infos {before} → {after}");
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
        // Plusieurs recherches à la fois (le débit reste réglé par `Tmdb`) ;
        // les écritures, elles, se font une par une.
        let lookups = futures::stream::iter(list.into_iter().filter_map(|(listing, origin)| {
            let source = source_key(&listing)?;
            Some(async move {
                let b = &listing.body;
                // Le nom du .torrent garde les marques de saison, l'année et
                // le type de fichier, que le titre nettoyé a perdus.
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
            // TMDB injoignable pour cette fiche : elle sera reprise au
            // prochain passage, les autres continuent.
            let Ok(found) = found else {
                failed += 1;
                continue;
            };
            let b = &listing.body;
            let cat = lock(catalogue)?;
            if let Some(found) = found {
                crate::scan::updated(SCAN_ID, b.category.as_str());
                if b.publisher == mine {
                    // Publication de ce PC : les infos entrent dans la fiche
                    // signée, transmise telle quelle aux pairs.
                    let mut body = listing.body.clone();
                    apply(&mut body, &found);
                    if let Ok(signed) = body.sign(key) {
                        let _ = cat.insert(&signed, &origin);
                    }
                } else if let Some(c) = complement(&listing.id(), &found, &mine, key) {
                    // Fiche d'un autre : complément signé à part.
                    let _ = cat.insert_complement(&c);
                }
            }
            cat.mark_tried(&source, now(), ALGO_VERSION)?;
        }
        // Tout le lot a échoué : TMDB ne répond plus, on reprendra bientôt.
        if total > 0 && failed == total {
            anyhow::bail!("TMDB ne répond pas");
        }
    }
}

/// Revérifie les fiches de dossier complétées par une ancienne version de la
/// recherche : si l'œuvre trouvée aujourd'hui diffère (ou n'est plus
/// trouvée), les infos TMDB posées à tort sont retirées et remplacées.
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

/// Retire d'une fiche de dossier de .torrent tout ce que TMDB y a ajouté
/// (ces fiches n'ont au départ ni résumé ni affiche).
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

/// Complément publiable pour la fiche `fiche_id` d'un autre éditeur.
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

/// Ajoute à une fiche, pour l'affichage, ce qu'un complément apporte.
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

/// Ajoute à une fiche ce qui lui manque, sans rien écraser.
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
        // La clé de source (premier identifiant) ne change pas.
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
