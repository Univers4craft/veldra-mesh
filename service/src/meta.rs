//! Autres sources d'infos que TMDB, pour que chaque catégorie ait son
//! affiche et son résumé :
//! - musique : MusicBrainz, Cover Art Archive, TheAudioDB, Deezer, iTunes ;
//! - livres : Google Books (clé facultative), Open Library ;
//! - logiciels : Wikidata, Chocolatey, Flathub ;
//! - documents : la presse sur Wikidata, sinon les sources des livres ;
//! - jeux : IGDB (clés Twitch de l'utilisateur, si enregistrées), Steam ;
//! - séries et animés que TMDB n'a pas trouvés : TVmaze et AniList (sans clé).
//!
//! Chaque source a son rythme et se met de côté si elle refuse (`pace`).
//!
//! Seules les fiches de ce PC sont complétées (elles sont re-signées et
//! repartent ainsi chez les pairs). Comme pour TMDB, une fiche non trouvée
//! est retentée après 30 jours ou quand la version de la recherche change.
//! Seul le titre de l'œuvre part vers ces services.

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
/// Sans nouvelle fiche, un passage de sécurité (voir `arrivals`).
const PASS_EVERY: Duration = Duration::from_secs(20 * 60);
/// Après un passage raté (sources injoignables), nouvel essai bientôt.
const RETRY_SOON: Duration = Duration::from_secs(120);
const BATCH: u32 = 40;
/// Version 3 : plusieurs sources par catégorie (Deezer, TheAudioDB, iTunes,
/// Google Books, Chocolatey, Flathub, presse sur Wikidata), les fiches
/// incomplètes sont toutes retentées.
const VERSION: u32 = 3;
/// Jeux : version 4, la boutique Steam complète IGDB (ou le remplace).
const GAMES_VERSION: u32 = 4;
const RETRY_AFTER: Duration = Duration::from_secs(30 * 24 * 3600);
/// Noms de ces sources dans l'onglet Scan.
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

/// Ce qu'une source a trouvé.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Info {
    /// Identifiant chez la source : (« musicbrainz », « … »).
    pub id: (&'static str, String),
    pub title: String,
    pub overview: String,
    pub year: Option<u16>,
    pub genres: Vec<String>,
    /// Artiste, auteur ou studio.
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

    /// Comme `json`, mais une requête refusée (4xx autre que 429 : titre
    /// que la source ne sait pas lire) vaut « rien trouvé ».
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

/// Source saturée (429, ou 503 chez MusicBrainz) : on attend ce qu'elle
/// demande (Retry-After, 5 à 30 s) avant de rendre l'erreur, pour que la
/// requête suivante ne tombe pas aussitôt dans le même refus.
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

/// Formats que le catalogue sait afficher (JPEG, PNG, WebP) : une icône
/// SVG ou ICO serait gardée sans jamais s'afficher, et empêcherait une
/// autre source de fournir une vraie image.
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
                eprintln!("infos (autres sources) : {e:#}");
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
    // « Autre » d'abord : une fiche rangée passe ensuite par sa source.
    match reclassify::pass(catalogue, key, &client, igdb.as_ref()).await {
        Ok(n) if n > 0 => eprintln!("catégorie « Autre » : {n} fiches rangées"),
        Err(e) => eprintln!("catégorie « Autre » : {e:#}"),
        _ => {}
    }
    let mut sources = sources::Sources::new(&client, igdb.as_ref()).await;
    let mine = key.public_key_hex();
    let mut completed = 0;
    loop {
        let retry_before = now().saturating_sub(RETRY_AFTER.as_secs());
        // Les jeux ont toujours une source (Steam), clés IGDB ou non.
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
            // Service injoignable : on réessaiera au prochain passage.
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
                // Jeux : le nom officiel remplace le nom de torrent
                // (« TEKKEN.8-Mephisto » → « Tekken 8 »).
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
        // Rien n'a répondu : les mêmes fiches reviendraient aussitôt, en
        // boucle. On s'arrête là, le prochain passage les reprendra.
        if failed == total {
            anyhow::bail!("sources d'infos injoignables");
        }
    }
    if completed > 0 {
        eprintln!("infos (autres sources) : {completed} fiches complétées");
    }
    Ok(())
}

/// Rythmes de toutes les sources, remis à zéro à chaque passage.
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

/// Ajoute à une fiche ce qui lui manque, sans rien écraser.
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

/// Texte brut d'un résumé en HTML (TVmaze, AniList).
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

/// Mots d'un titre, en minuscules, sans accents ni ponctuation.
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

/// Part des mots du titre trouvé présents dans la recherche, et
/// inversement : 1.0 quand les deux titres ont les mêmes mots.
pub fn similarity(query: &str, found: &str) -> f64 {
    let (q, f) = (words(query), words(found));
    if q.is_empty() || f.is_empty() {
        return 0.0;
    }
    let in_q = f.iter().filter(|w| q.contains(w)).count() as f64 / f.len() as f64;
    let in_f = q.iter().filter(|w| f.contains(w)).count() as f64 / q.len() as f64;
    in_q.min(in_f)
}

/// Titre à chercher : nom de release nettoyé (sans qualité, groupe…).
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
