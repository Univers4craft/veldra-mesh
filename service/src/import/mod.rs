//! Import of real content into the catalogue, following Settings > Sources:
//! the free works of Archive.org (default source) and the sources that
//! the user adds themselves (Archive.org collection or RSS feed of
//! torrents). All sources are read in parallel.
//!
//! Listings are signed by this PC's import key (`import-key`) and
//! stored with their origin: "archive" for Archive.org, the identifier of
//! the source ("src1"...) for a personal source. Turning off a source
//! removes its listings. The same work is never imported twice.

mod archive;
pub mod classify;
pub mod folder;

/// A folder torrent seen alive less than an hour ago is not
/// probed again when the folder is re-read (see `crate::health`).
const FRESH_ALIVE: u64 = 3600;
mod rss;
pub use rss::total_length;
pub mod suggest;
pub mod text;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::sync::Semaphore;
use veldra_core::listing::{Category, ListingBody};
use veldra_core::sources::CatalogueSources;
use veldra_core::Identity;

use crate::catalogue::{source_key, Catalogue};

/// Origin of the Archive.org listings (default source).
pub const ARCHIVE: &str = "archive";
/// Simultaneous requests to the same site: stay polite.
const PARALLEL: usize = 4;

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportStatus {
    pub running: bool,
    pub imported: u32,
    pub last_error: Option<String>,
    pub finished_at: Option<u64>,
    /// Error of the last read, per source (origin).
    pub source_errors: std::collections::BTreeMap<String, String>,
    /// .torrent folders: torrents still shared at the last
    /// full read, per source (folder listings do not say which
    /// folder they come from).
    pub folder_counts: std::collections::BTreeMap<String, u32>,
}

/// A source to read during an import.
enum Job {
    Archive {
        origin: String,
        pseudo: String,
        collection: archive::Collection,
        adult: bool,
    },
    Rss {
        origin: String,
        pseudo: String,
        url: String,
        name: String,
        category: Category,
        adult: bool,
    },
    /// .torrent folder of the user (see `folder`).
    Folder {
        origin: String,
        pseudo: String,
        dir: std::path::PathBuf,
        name: String,
        /// `None`: "Automatic" category.
        category: Option<Category>,
        adult: bool,
    },
}

impl Job {
    fn origin(&self) -> &str {
        match self {
            Job::Archive { origin, .. } | Job::Rss { origin, .. } | Job::Folder { origin, .. } => {
                origin
            }
        }
    }
}

#[derive(Clone)]
pub struct Importer {
    status: Arc<Mutex<ImportStatus>>,
    catalogue: Arc<Mutex<Catalogue>>,
    key: Arc<Identity>,
    /// Key that signs the listings of a folder's public torrents: these
    /// listings are indeed publications of the user.
    share_key: Arc<Identity>,
    rt: tokio::runtime::Handle,
    /// Wakes the info search (TMDB) after an import.
    wake: Arc<tokio::sync::Notify>,
    /// DHT node, to know whether the torrents of a folder still have peers.
    dht: folder::SharedDht,
    /// Increases on each change of sources; an import started before a
    /// change stops and adds nothing more (see `cancelled`).
    generation: Arc<AtomicU64>,
    /// Generation of the current import.
    running_generation: Arc<AtomicU64>,
    /// Sources to re-read as soon as the current import ends.
    queued: Arc<Mutex<Option<CatalogueSources>>>,
}

impl Importer {
    pub fn new(
        rt: tokio::runtime::Handle,
        catalogue: Arc<Mutex<Catalogue>>,
        key: Identity,
        share_key: Identity,
        wake: Arc<tokio::sync::Notify>,
    ) -> Self {
        let status = ImportStatus {
            finished_at: load_last_run(),
            folder_counts: load_folder_counts(),
            ..ImportStatus::default()
        };
        Self {
            status: Arc::new(Mutex::new(status)),
            catalogue,
            key: Arc::new(key),
            share_key: Arc::new(share_key),
            rt,
            wake,
            dht: folder::SharedDht::default(),
            generation: Arc::default(),
            running_generation: Arc::default(),
            queued: Arc::default(),
        }
    }

    /// Public key that signs the user's publications.
    pub fn share_publisher(&self) -> String {
        self.share_key.public_key_hex()
    }

    /// Signs with the share key and stores in the catalogue a publication of
    /// the user (origin "moi", passed on to peers), then wakes the
    /// info search. Returns the listing's identifier.
    pub fn publish_own(&self, body: ListingBody) -> Result<String, String> {
        let listing = body.sign(&self.share_key).map_err(|e| e.to_string())?;
        let id = listing.id();
        self.catalogue
            .lock()
            .map_err(|_| "Catalogue indisponible.".to_owned())?
            .insert(&listing, crate::shares::ORIGIN)?;
        crate::arrivals::new_listing();
        self.wake.notify_one();
        Ok(id)
    }

    /// Provides the DHT node, once started.
    pub fn set_dht(&self, dht: mainline::Dht) {
        let _ = self.dht.set(dht);
    }

    /// Shared DHT node (empty until it has started).
    pub fn dht(&self) -> folder::SharedDht {
        self.dht.clone()
    }

    pub fn status(&self) -> ImportStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Re-reads the sources only if the last read is older than the
    /// chosen frequency, or if an active source still has no listing.
    /// At startup, the saved catalogue is enough.
    pub fn start_if_due(&self, sources: &CatalogueSources) {
        let status = self.status();
        let stale = due(status.finished_at, sources.refresh_secs());
        // The listings of a .torrent folder are published (origin "moi"):
        // its listing count says whether it has already been read. Without it, the import
        // restarted at each startup and, being long, never finished.
        let empty = self.catalogue.lock().is_ok_and(|c| {
            let counts = c.origin_counts().unwrap_or_default();
            active_origins(sources).iter().any(|o| {
                !counts.iter().any(|(origin, n)| origin == o && *n > 0)
                    && status.folder_counts.get(o).is_none_or(|n| *n == 0)
            })
        });
        if stale || empty {
            self.start(sources);
        }
    }

    /// Counts, in the background, the listings of each .torrent folder that
    /// does not have a figure yet (before its first full read):
    /// folder fingerprints present in the catalogue.
    pub fn count_folders(&self, sources: &CatalogueSources) {
        let known = self
            .status
            .lock()
            .map(|s| s.folder_counts.clone())
            .unwrap_or_default();
        let todo: Vec<(String, std::path::PathBuf)> = sources
            .custom
            .iter()
            .filter(|c| c.kind == "dossier" && c.enabled && !known.contains_key(&c.id))
            .map(|c| (c.id.clone(), folder::dir_of(&c.value)))
            .collect();
        if todo.is_empty() {
            return;
        }
        let this = self.clone();
        let publisher = self.share_key.public_key_hex();
        self.rt.spawn_blocking(move || {
            for (id, dir) in todo {
                let Ok(found) = folder::scan(&dir) else {
                    continue;
                };
                let n = this.catalogue.lock().map_or(0, |cat| {
                    found
                        .iter()
                        .filter(|f| {
                            cat.has_source(&folder::source_key(&publisher, &f.hash))
                                .unwrap_or(false)
                        })
                        .count()
                });
                if let Ok(mut s) = this.status.lock() {
                    // A full read may have finished in the meantime: it takes precedence.
                    s.folder_counts
                        .entry(id)
                        .or_insert(u32::try_from(n).unwrap_or(u32::MAX));
                    save_folder_counts(&s.folder_counts);
                }
            }
        });
    }

    /// Starts an import of all active sources, unless one is already running.
    /// Once, at startup: import listings still signed by the
    /// import key (before their publication) are re-signed by the
    /// share key, with the nickname and a cleaned magnet link. Their content (including
    /// what TMDB added to them) is kept, and no duplicate remains.
    pub fn republish(&self, sources: &CatalogueSources) -> usize {
        let pseudo = pseudo_of(sources);
        let old_key = self.key.public_key_hex();
        let share = self.share_key.public_key_hex();
        let Ok(cat) = self.catalogue.lock() else {
            return 0;
        };
        let Ok(old) = cat.signed_by(&old_key) else {
            return 0;
        };
        let mut moved = 0;
        for (listing, origin) in old {
            let id = listing.id();
            let mut body = publication(listing.body, &pseudo);
            body.publisher = share.clone();
            if let Ok(signed) = body.sign(&self.share_key) {
                if cat.insert(&signed, &origin).is_ok() {
                    moved += 1;
                }
            }
            // The old copy goes away in every case: a listing that no longer
            // passes validation will be re-read at the next import.
            let _ = cat.remove_id(&id);
        }
        moved
    }

    pub fn start(&self, sources: &CatalogueSources) {
        let jobs = jobs(sources);
        if jobs.is_empty() {
            return;
        }
        {
            let Ok(mut s) = self.status.lock() else {
                return;
            };
            if s.running {
                // Re-read right after, with these sources.
                if let Ok(mut q) = self.queued.lock() {
                    *q = Some(sources.clone());
                }
                return;
            }
            self.running_generation
                .store(self.generation.load(Ordering::SeqCst), Ordering::SeqCst);
            *s = ImportStatus {
                running: true,
                finished_at: s.finished_at,
                folder_counts: std::mem::take(&mut s.folder_counts),
                ..ImportStatus::default()
            };
        }
        let this = self.clone();
        self.rt.spawn(async move {
            let result = this.run(jobs).await;
            if let Ok(mut s) = this.status.lock() {
                s.running = false;
                // Complete failure (no Internet): we will retry sooner.
                if result.is_ok() {
                    s.finished_at = Some(text::now());
                    save_last_run(text::now());
                }
                save_folder_counts(&s.folder_counts);
                s.last_error = result.err().map(|e| format!("{e:#}"));
            }
            this.wake.notify_one();
            let next = this.queued.lock().ok().and_then(|mut q| q.take());
            if let Some(sources) = next {
                this.start(&sources);
            }
        });
    }

    /// True if the sources changed since the current import was
    /// started: what it reads no longer matches the settings.
    fn cancelled(&self) -> bool {
        self.generation.load(Ordering::SeqCst) != self.running_generation.load(Ordering::SeqCst)
    }

    /// Applies a change of sources: removes the listings of sources
    /// turned off or deleted, then imports those that just appeared.
    pub fn sync(&self, old: &CatalogueSources, new: &CatalogueSources) {
        let (before, after) = (active_origins(old), active_origins(new));
        let changed = after.iter().any(|o| !before.contains(o)) || new.custom != old.custom;
        if changed || before != after {
            // The current import (old settings) stops there.
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        if let Ok(cat) = self.catalogue.lock() {
            // The listings of a .torrent folder have the origin "moi" (they
            // are published): turning off or modifying a folder removes them by
            // their source key, without touching the real shares.
            let folder_changed = old.custom.iter().any(|o| {
                o.kind == "dossier"
                    && o.enabled
                    && !new.custom.iter().any(|n| {
                        // Other category ("Automatic" included): listings redone.
                        n.id == o.id
                            && n.kind == o.kind
                            && n.value == o.value
                            && n.category == o.category
                            && n.adult == o.adult
                            && n.enabled
                    })
            });
            if folder_changed {
                let _ = cat.remove_folder_listings(&self.share_key.public_key_hex());
            }
            for gone in before.iter().filter(|o| !after.contains(o)) {
                let _ = cat.remove_origin(gone);
            }
            // A modified source (other address) starts from zero.
            for c in &new.custom {
                if old.custom.iter().any(|o| {
                    o.id == c.id && (o.value != c.value || o.kind != c.kind || o.adult != c.adult)
                }) {
                    let _ = cat.remove_origin(&c.id);
                }
            }
        }
        if changed {
            self.start(new);
        }
    }

    async fn run(&self, jobs: Vec<Job>) -> anyhow::Result<()> {
        // Archive.org sometimes takes more than 30 s to answer a search.
        let client = crate::vpn::client()
            .timeout(Duration::from_secs(90))
            .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let safe = crate::safe_http::client(Duration::from_secs(30))?;
        let total = jobs.len();
        let mut tasks = tokio::task::JoinSet::new();
        for job in jobs {
            let (this, client, safe) = (self.clone(), client.clone(), safe.clone());
            let origin = job.origin().to_owned();
            tasks.spawn(async move { (origin, this.run_job(&client, &safe, job).await) });
        }
        let mut errors = Vec::new();
        while let Some(done) = tasks.join_next().await {
            if let Ok((origin, Err(e))) = done {
                let message = format!("{e:#}");
                if let Ok(mut s) = self.status.lock() {
                    s.source_errors.insert(origin, message.clone());
                }
                errors.push(message);
            }
        }
        match errors.len() {
            0 => Ok(()),
            n if n == total => anyhow::bail!("Aucune source n'a répondu : {}", errors.join(" ; ")),
            _ => {
                eprintln!("import: {}", errors.join(" ; "));
                Ok(())
            }
        }
    }

    /// `safe`: client reserved for addresses coming from other users.
    async fn run_job(
        &self,
        client: &reqwest::Client,
        safe: &reqwest::Client,
        job: Job,
    ) -> anyhow::Result<()> {
        let limit = Arc::new(Semaphore::new(PARALLEL));
        // Imports are published like shares: signed by the
        // share key, which therefore appears as publisher.
        let publisher = self.share_key.public_key_hex();
        let (origin, pseudo, bodies, adult) = match job {
            Job::Archive {
                origin,
                pseudo,
                collection,
                adult,
            } => {
                let docs = archive::search(client, &collection).await?;
                let bodies: Vec<ListingBody> = docs
                    .iter()
                    .filter_map(|d| archive::body_from(d, &collection, &publisher))
                    .collect();
                (origin, pseudo, bodies, adult)
            }
            Job::Rss {
                origin,
                pseudo,
                url,
                name,
                category,
                adult,
            } => {
                // An address that could have been proposed by another
                // user must only lead to public addresses.
                let guarded = veldra_core::proposal::check_shareable("rss", &url).is_ok();
                let feed = rss::Feed {
                    url,
                    name,
                    category,
                    guarded,
                };
                let client = if guarded { safe } else { client };
                let bodies = rss::fetch(client, &feed, &publisher, &limit).await?;
                (origin, pseudo, bodies, adult)
            }
            Job::Folder {
                origin,
                pseudo,
                dir,
                name,
                category,
                adult,
            } => {
                return self
                    .run_folder(&origin, dir, &name, &pseudo, category, adult)
                    .await
            }
        };
        let bodies: Vec<ListingBody> = bodies
            .into_iter()
            .map(|b| marked(publication(b, &pseudo), adult))
            .collect();
        let mut tasks = tokio::task::JoinSet::new();
        for body in bodies {
            if self.known(&body) {
                continue;
            }
            let (client, limit, this, origin) =
                (client.clone(), limit.clone(), self.clone(), origin.clone());
            tasks.spawn(async move {
                let mut body = body;
                if let Some(id) = body.external_ids.get("archive_org").cloned() {
                    let _permit = limit.acquire().await;
                    body.image_hex = archive::thumbnail(&client, &id).await;
                }
                this.insert_with_key(body, &origin, &this.share_key)
            });
        }
        while let Some(done) = tasks.join_next().await {
            if matches!(done, Ok(true)) {
                if let Ok(mut s) = self.status.lock() {
                    s.imported += 1;
                }
            }
        }
        Ok(())
    }

    /// Checks each public torrent of the folder on the DHT: the live ones
    /// enter (or stay in) the catalogue, the others leave it.
    async fn run_folder(
        &self,
        origin: &str,
        dir: std::path::PathBuf,
        name: &str,
        pseudo: &str,
        category: Option<Category>,
        adult: bool,
    ) -> anyhow::Result<()> {
        let found = tokio::task::spawn_blocking(move || folder::scan(&dir)).await??;
        anyhow::ensure!(!found.is_empty(), "aucun torrent public dans ce dossier");
        // To download from these .torrent files rather than by magnet.
        let paths: Vec<_> = found
            .iter()
            .map(|f| (f.hash.clone(), f.path.clone()))
            .collect();
        if let Err(e) =
            tokio::task::spawn_blocking(move || crate::torrent::local::remember(paths)).await?
        {
            eprintln!("import: local .torrent index impossible ({e:#})");
        }
        let publisher = self.share_key.public_key_hex();
        let limit = Arc::new(Semaphore::new(folder::parallel()));
        let mut tasks = tokio::task::JoinSet::new();
        for item in found {
            let (this, limit, name, publisher, pseudo) = (
                self.clone(),
                limit.clone(),
                name.to_owned(),
                publisher.clone(),
                pseudo.to_owned(),
            );
            tasks.spawn(async move {
                let _permit = limit.acquire().await;
                if this.cancelled() {
                    return Ok((false, false));
                }
                let key = folder::source_key(&publisher, &item.hash);
                // Seen alive recently (by this PC or another Veldra) and
                // already in the catalogue: no need for a new DHT probe.
                let fresh = this.catalogue.lock().ok().is_some_and(|c| {
                    c.source_category(&key)
                        .ok()
                        .flatten()
                        .is_some_and(|stored| stored != "autre")
                        && c.seen_alive_within(&item.hash, FRESH_ALIVE, crate::import::text::now())
                });
                if fresh && category.is_none() {
                    return Ok((true, false));
                }
                let peers = folder::peers(&this.dht, &item.hash).await?;
                if let Ok(cat) = this.catalogue.lock() {
                    let _ = cat.record_check(
                        &item.hash,
                        peers.min(u32::MAX as usize) as u32,
                        crate::import::text::now(),
                    );
                }
                if peers == 0 {
                    if let Ok(cat) = this.catalogue.lock() {
                        let _ = cat.remove_source(&key);
                    }
                    return Ok((false, false));
                }
                let body = marked(
                    publication(
                        folder::body(&item, peers, category, &name, &publisher),
                        &pseudo,
                    ),
                    adult,
                );
                // Already in the catalogue and still alive: we keep the listing (and
                // what TMDB or the sorting put in it). In "Automatic", its
                // category may have been corrected since ("Other" sorted into
                // series): redoing it would change its identifier at each
                // re-read of the folder, and the displayed listing would become
                // "not found". It is only redone if the category
                // imposed on the folder has changed, or if an "Other" listing is
                // now recognized.
                let stored = this
                    .catalogue
                    .lock()
                    .ok()
                    .and_then(|c| c.source_category(&key).ok().flatten());
                match stored {
                    Some(c)
                        if category.is_none()
                            && (c != "autre" || body.category.as_str() == "autre") =>
                    {
                        return Ok((true, false))
                    }
                    Some(c) if c == body.category.as_str() => return Ok((true, false)),
                    Some(_) => {
                        if let Ok(cat) = this.catalogue.lock() {
                            let _ = cat.forget_tries(&key);
                        }
                    }
                    None => {}
                }
                let inserted = this.insert_with_key(body, crate::shares::ORIGIN, &this.share_key);
                Ok::<(bool, bool), anyhow::Error>((inserted, inserted))
            });
        }
        let mut failure = None;
        let mut alive = 0u32;
        while let Some(done) = tasks.join_next().await {
            match done {
                Ok(Ok((live, inserted))) => {
                    alive += u32::from(live);
                    if inserted {
                        if let Ok(mut s) = self.status.lock() {
                            s.imported += 1;
                        }
                    }
                }
                Ok(Err(e)) => failure = Some(e),
                _ => {}
            }
        }
        if !self.cancelled() {
            if let Ok(mut s) = self.status.lock() {
                s.folder_counts.insert(origin.to_owned(), alive);
            }
        }
        failure.map_or(Ok(()), Err)
    }

    /// True if this work is already in the catalogue (same source, same key).
    fn known(&self, body: &ListingBody) -> bool {
        let Some((name, id)) = body.external_ids.iter().next() else {
            return false;
        };
        let key = format!("{}:{name}:{id}", body.publisher);
        self.catalogue
            .lock()
            .map(|c| c.has_source(&key).unwrap_or(false))
            .unwrap_or(true)
    }

    #[cfg(test)]
    fn insert(&self, body: ListingBody, origin: &str) -> bool {
        self.insert_with_key(body, origin, &self.key)
    }

    fn insert_with_key(&self, body: ListingBody, origin: &str, key: &Identity) -> bool {
        if self.cancelled() {
            return false;
        }
        let Ok(listing) = body.sign(key) else {
            return false;
        };
        debug_assert!(source_key(&listing).is_some());
        let added = self
            .catalogue
            .lock()
            .map(|c| c.insert(&listing, origin).is_ok())
            .unwrap_or(false);
        if added {
            crate::arrivals::new_listing();
        }
        added
    }
}

/// Origins of the listings of the active sources.
fn active_origins(s: &CatalogueSources) -> Vec<String> {
    let mut v: Vec<String> = s
        .custom
        .iter()
        .filter(|c| c.enabled)
        .map(|c| c.id.clone())
        .collect();
    if s.archive_org {
        v.push(ARCHIVE.into());
    }
    v
}

/// True if no read took place or if the last one dates from `secs`.
fn due(last: Option<u64>, secs: u64) -> bool {
    last.map_or(true, |t| text::now().saturating_sub(t) >= secs)
}

fn last_run_file() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join("import.json")
}

fn load_last_run() -> Option<u64> {
    let raw = std::fs::read(last_run_file()).ok()?;
    let v: serde_json::Value = serde_json::from_slice(&raw).ok()?;
    v.get("finished_at")?.as_u64()
}

fn save_last_run(at: u64) {
    let json = serde_json::json!({ "finished_at": at }).to_string();
    if let Err(e) = std::fs::write(last_run_file(), json) {
        eprintln!("import: saving the date impossible ({e})");
    }
}

fn folder_counts_file() -> std::path::PathBuf {
    veldra_core::paths::data_dir().join("dossiers-compte.json")
}

fn load_folder_counts() -> std::collections::BTreeMap<String, u32> {
    std::fs::read(folder_counts_file())
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

fn save_folder_counts(counts: &std::collections::BTreeMap<String, u32>) {
    if let Ok(json) = serde_json::to_vec(counts) {
        let _ = std::fs::write(folder_counts_file(), json);
    }
}

fn jobs(sources: &CatalogueSources) -> Vec<Job> {
    let mut jobs = Vec::new();
    let default_pseudo = pseudo_of(sources);
    if sources.archive_org {
        for collection in archive::builtin() {
            jobs.push(Job::Archive {
                origin: ARCHIVE.into(),
                pseudo: default_pseudo.clone(),
                collection,
                adult: false,
            });
        }
    }
    for c in sources.custom.iter().filter(|c| c.enabled) {
        let category = Category::parse(&c.category).unwrap_or(Category::Other);
        let pseudo = if c.pseudo.trim().is_empty() {
            default_pseudo.clone()
        } else {
            c.pseudo.trim().to_owned()
        };
        jobs.push(match c.kind.as_str() {
            "archive" => Job::Archive {
                origin: c.id.clone(),
                pseudo,
                collection: archive::Collection::custom(&c.value, category),
                adult: c.adult,
            },
            "dossier" => Job::Folder {
                origin: c.id.clone(),
                pseudo,
                dir: folder::dir_of(&c.value),
                name: c.name.clone(),
                category: (c.category != veldra_core::sources::AUTO_CATEGORY).then_some(category),
                adult: c.adult,
            },
            _ => Job::Rss {
                origin: c.id.clone(),
                pseudo,
                url: c.value.clone(),
                name: c.name.clone(),
                category,
                adult: c.adult,
            },
        });
    }
    jobs
}

/// The user's nickname to sign their publications: that of one of
/// their sources (the client fills it in when adding), otherwise "Anonyme".
pub fn pseudo_of(sources: &CatalogueSources) -> String {
    sources
        .custom
        .iter()
        .map(|c| c.pseudo.trim())
        .find(|p| !p.is_empty())
        .unwrap_or("Anonyme")
        .to_owned()
}

/// Tag of a listing that stays on this PC: private torrent, or link that
/// carried a personal key (sign of a private tracker).
pub const PRIVATE_TAG: &str = "prive";

/// Prepares an import listing for publication: the displayed publisher is
/// the user's nickname, and the magnet link only keeps open
/// trackers. A listing whose link carried a personal key is marked
/// private: it stays in the catalogue but is not passed on to peers.
/// Tag put on the listings of a content X source: it travels
/// with the signed listing, and each Veldra that hides X hides it.
pub const ADULT_TAG: &str = "adulte";

fn marked(mut body: ListingBody, adult: bool) -> ListingBody {
    if adult && !body.tags.iter().any(|t| t == ADULT_TAG) {
        if body.tags.len() >= veldra_core::listing::MAX_TAGS {
            if let Some(i) = body.tags.iter().position(|t| t != PRIVATE_TAG) {
                body.tags.remove(i);
            }
        }
        body.tags.push(ADULT_TAG.into());
    }
    body
}

fn publication(mut body: ListingBody, pseudo: &str) -> ListingBody {
    body.publisher_name = text::clip(pseudo, 60);
    if let Some(m) = body.magnet.take() {
        let (clean, had_secret) = public_magnet(&m);
        if had_secret && !body.tags.iter().any(|t| t == PRIVATE_TAG) {
            body.tags.truncate(veldra_core::listing::MAX_TAGS - 1);
            body.tags.push(PRIVATE_TAG.into());
        }
        body.magnet = Some(clean);
    }
    body
}

/// Publishable magnet link: fingerprint, name and only the addresses known
/// to be public (refusal by default). Also indicates whether a
/// removed address carried a personal key.
pub fn public_magnet(magnet: &str) -> (String, bool) {
    let Some((head, query)) = magnet.split_once('?') else {
        return (magnet.to_owned(), false);
    };
    let mut had_secret = false;
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| match pair.split_once('=') {
            Some(("xt" | "dn" | "xl", _)) => true,
            Some(("tr", value)) => {
                let url = text::decode(value);
                had_secret |= has_secret(&url);
                is_open_tracker(&url)
            }
            Some(("xs" | "as" | "ws", value)) => {
                let url = text::decode(value);
                had_secret |= has_secret(&url);
                is_public_host(&url)
            }
            _ => false,
        })
        .collect();
    (format!("{head}?{}", kept.join("&")), had_secret)
}

/// Open tracker: UDP, or HTTP(S) on "/announce" without parameter or
/// path segment that looks like a passkey.
pub(crate) fn is_open_tracker(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if has_userinfo_or_fragment(&parsed) {
        return false;
    }
    match parsed.scheme() {
        "udp" => parsed.query().is_none() && !has_secret(url),
        "http" | "https" => parsed.query().is_none() && parsed.path() == "/announce",
        _ => false,
    }
}

/// Public .torrent file address: Archive.org only.
fn is_public_host(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && !has_userinfo_or_fragment(&u)
            && u.query().is_none()
            && u.host_str()
                .is_some_and(|h| h == "archive.org" || h.ends_with(".archive.org"))
    })
}

/// Identifier, password or fragment in the address: treated as
/// a personal key.
fn has_userinfo_or_fragment(u: &reqwest::Url) -> bool {
    !u.username().is_empty() || u.password().is_some() || u.fragment().is_some()
}

/// Address that carries a personal key: known parameter, or path
/// segment that looks like a passkey (long run of letters and digits).
fn has_secret(url: &str) -> bool {
    const SECRET_PARAMS: [&str; 10] = [
        "passkey", "pk", "token", "key", "apikey", "api_key", "auth", "authkey", "uid", "secure",
    ];
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return true;
    };
    if has_userinfo_or_fragment(&parsed) {
        return true;
    }
    let secret_param = parsed
        .query_pairs()
        .any(|(k, _)| SECRET_PARAMS.contains(&k.to_ascii_lowercase().as_str()));
    let secret_path = parsed.path_segments().is_some_and(|mut segs| {
        segs.any(|s| {
            s.len() >= 24
                && s.chars().all(|c| c.is_ascii_alphanumeric())
                && s.chars().any(|c| c.is_ascii_digit())
                && s.chars().any(|c| c.is_ascii_alphabetic())
        })
    });
    secret_param || secret_path
}

/// Canonical magnet link: fingerprint, name, trackers and, in `xs`, the address
/// of a .torrent file when the source provides one.
pub fn magnet(btih: &str, title: &str, trackers: &[String], torrent_url: Option<&str>) -> String {
    let mut m = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        btih.to_lowercase(),
        text::encode(title)
    );
    for tr in trackers.iter().take(10) {
        m.push_str(&format!("&tr={}", text::encode(tr)));
    }
    if let Some(url) = torrent_url {
        m.push_str(&format!("&xs={}", text::encode(url)));
    }
    m
}

/// Valid BitTorrent v1 fingerprint (40 hexadecimal characters).
pub fn is_btih(h: &str) -> bool {
    h.len() == 40 && h.bytes().all(|b| b.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_x_marked_and_cut_if_hidden() {
        let mut body = ListingBody {
            version: veldra_core::listing::FORMAT_VERSION,
            category: Category::Film,
            title: "Film".into(),
            year: None,
            description: String::new(),
            tags: vec![PRIVATE_TAG.into()],
            details: Default::default(),
            external_ids: Default::default(),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: String::new(),
            publisher_name: String::new(),
            published_at: 1,
        };
        assert_eq!(marked(body.clone(), false).tags, [PRIVATE_TAG]);
        body = marked(body, true);
        assert_eq!(body.tags, [PRIVATE_TAG, ADULT_TAG]);
        assert_eq!(marked(body, true).tags.len(), 2);

        let mut settings = veldra_core::settings::Settings::default();
        settings.sources.custom.push(CustomSource {
            id: "src1".into(),
            kind: "rss".into(),
            name: "X".into(),
            value: "https://exemple.org/x.xml".into(),
            category: "film".into(),
            enabled: true,
            shared: false,
            pseudo: String::new(),
            adult: true,
        });
        assert!(active_origins(&settings.active_sources())
            .iter()
            .all(|o| o != "src1"));
        settings.hide_adult = false;
        assert!(active_origins(&settings.active_sources())
            .iter()
            .any(|o| o == "src1"));
    }
    use veldra_core::sources::CustomSource;

    fn importer() -> (Importer, tokio::runtime::Runtime) {
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let cat = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        (
            Importer::new(
                rt.handle().clone(),
                cat,
                Identity::generate(),
                Identity::generate(),
                Arc::default(),
            ),
            rt,
        )
    }

    #[test]
    fn one_task_per_active_source() {
        let mut s = CatalogueSources::default();
        let n = jobs(&s).len();
        assert!(n > 3);
        s.custom.push(CustomSource {
            id: "src1".into(),
            kind: "rss".into(),
            name: "Mon flux".into(),
            value: "https://exemple.org/flux.xml".into(),
            category: "film".into(),
            enabled: true,
            shared: false,
            pseudo: String::new(),
            adult: false,
        });
        assert_eq!(jobs(&s).len(), n + 1);
        s.archive_org = false;
        assert_eq!(jobs(&s).len(), 1);
    }

    #[test]
    fn cutting_a_source_removes_its_listings() {
        let (imp, _rt) = importer();
        let body = archive::tests::sample(&imp.key.public_key_hex());
        assert!(imp.insert(body.clone(), ARCHIVE));
        assert!(imp.known(&body));
        let on = CatalogueSources {
            custom: vec![],
            ..Default::default()
        };
        let off = CatalogueSources {
            archive_org: false,
            ..on.clone()
        };
        imp.sync(&on, &off);
        assert!(!imp.known(&body));
    }

    #[test]
    fn folder_published_then_removed_without_touching_shares() {
        let (imp, _rt) = importer();
        let share = imp.share_key.public_key_hex();
        let mut torrent = archive::tests::sample(&share);
        torrent.external_ids = [("dossier".to_owned(), "a".repeat(40))].into();
        assert!(imp.insert_with_key(torrent.clone(), crate::shares::ORIGIN, &imp.share_key));
        assert!(imp.known(&torrent));
        // A real share of the user, same origin "moi".
        let mut mine = archive::tests::sample(&share);
        mine.external_ids = [("partage".to_owned(), "b".repeat(40))].into();
        assert!(imp.insert_with_key(mine.clone(), crate::shares::ORIGIN, &imp.share_key));

        let folder = CustomSource {
            id: "src2".into(),
            kind: "dossier".into(),
            name: "Torrents".into(),
            value: "/tmp/torrents".into(),
            category: "film".into(),
            enabled: true,
            shared: false,
            pseudo: String::new(),
            adult: false,
        };
        let on = CatalogueSources {
            archive_org: false,
            custom: vec![folder.clone()],
            ..Default::default()
        };
        let off = CatalogueSources {
            custom: vec![CustomSource {
                enabled: false,
                ..folder
            }],
            ..on.clone()
        };
        imp.sync(&on, &off);
        assert!(!imp.known(&torrent));
        assert!(imp.known(&mine));
    }

    #[test]
    fn listing_signed_by_another_key_is_refused() {
        // Publisher = share key but signature by the import key:
        // the listing would be invalid (error fixed in `run_job`).
        let (imp, _rt) = importer();
        let body = archive::tests::sample(&imp.share_key.public_key_hex());
        assert!(!imp.insert(body, ARCHIVE));
    }

    #[test]
    fn magnet_links_without_personal_key() {
        let m = format!(
            "magnet:?xt=urn:btih:{h}&dn=Film&tr={a}&tr={b}&tr={c}&xs={d}&xs={e}",
            h = "a".repeat(40),
            a = text::encode("udp://tracker.opentrackr.org:1337/announce"),
            b = text::encode("https://tracker.prive.example/announce?passkey=abc123"),
            c = text::encode("https://t.example/0123456789abcdef0123456789abcdef/announce"),
            d = text::encode("https://flux.example/dl/42.torrent?token=secret"),
            e = text::encode("https://archive.org/download/silentfilmcollection2024ab/x.torrent"),
        );
        let (clean, had_secret) = public_magnet(&m);
        assert!(had_secret);
        assert!(clean.contains("opentrackr"));
        assert!(clean.contains("archive.org"));
        assert!(!clean.contains("passkey"));
        assert!(!clean.contains("0123456789abcdef"));
        assert!(!clean.contains("secret"));
        assert!(clean.starts_with("magnet:?xt=urn:btih:"));
        // Identifier or fragment in the address: removed and flagged.
        for url in [
            "https://moi:secret@tracker.example/announce",
            "https://tracker.example/announce#passkey",
            "udp://moi@tracker.example:80/announce",
        ] {
            let m = format!(
                "magnet:?xt=urn:btih:{}&tr={}",
                "a".repeat(40),
                text::encode(url)
            );
            let (clean, had_secret) = public_magnet(&m);
            assert!(had_secret && !clean.contains("tr="), "{url}");
        }
        // Unreadable address: removed by default.
        let (clean, _) = public_magnet(&format!("magnet:?xt=urn:btih:{}&tr=%%%", "a".repeat(40)));
        assert!(!clean.contains("tr="));
        // Open tracker without a key: kept, nothing private.
        let open = format!(
            "magnet:?xt=urn:btih:{}&tr={}",
            "a".repeat(40),
            text::encode("udp://tracker.opentrackr.org:1337/announce")
        );
        assert_eq!(public_magnet(&open), (open.clone(), false));
    }

    #[test]
    fn private_torrent_never_transmitted() {
        let (imp, _rt) = importer();
        let share = imp.share_key.public_key_hex();
        let mut body = archive::tests::sample(&share);
        body.external_ids = [("rss".to_owned(), "d".repeat(40))].into();
        body.magnet = Some(format!(
            "magnet:?xt=urn:btih:{}&tr={}",
            "d".repeat(40),
            text::encode("https://tracker.prive.example/announce?passkey=abc")
        ));
        let body = publication(body, "damien");
        assert!(body.tags.iter().any(|t| t == PRIVATE_TAG));
        assert!(!body.magnet.as_deref().unwrap().contains("passkey"));
        assert!(imp.insert_with_key(body.clone(), "src1", &imp.share_key));
        assert!(imp.known(&body), "gardé sur ce PC");
        let cat = imp.catalogue.lock().unwrap();
        assert!(cat.since(0, 10).unwrap().is_empty(), "pas transmis");
    }

    #[test]
    fn rss_import_publishes_valid_with_the_pseudo() {
        let (imp, _rt) = importer();
        let share = imp.share_key.public_key_hex();
        let mut body = archive::tests::sample(&share);
        body.external_ids = [("rss".to_owned(), "c".repeat(40))].into();
        body.publisher_name = "Mon flux privé".into();
        let body = publication(body, "damien");
        assert_eq!(body.publisher_name, "damien");
        assert!(imp.insert_with_key(body.clone(), "src1", &imp.share_key));
        let cat = imp.catalogue.lock().unwrap();
        let sent = cat.since(0, 10).unwrap();
        assert_eq!(sent.len(), 1, "les imports sont transmis aux pairs");
        let (_, listing) = &sent[0];
        assert_eq!(listing.verify(), Ok(()));
        assert_eq!(listing.body.publisher, share);
        assert_eq!(listing.body.publisher_name, "damien");
    }

    #[test]
    fn republication_without_duplicate() {
        let (imp, _rt) = importer();
        let old = archive::tests::sample(&imp.key.public_key_hex());
        assert!(imp.insert(old.clone(), "src1"));
        let sources = CatalogueSources {
            custom: vec![CustomSource {
                id: "src1".into(),
                kind: "rss".into(),
                name: "Flux".into(),
                value: "https://exemple.org/flux.xml".into(),
                category: "film".into(),
                enabled: true,
                shared: false,
                pseudo: "damien".into(),
                adult: false,
            }],
            ..Default::default()
        };
        assert_eq!(imp.republish(&sources), 1);
        // A second time: nothing left to do.
        assert_eq!(imp.republish(&sources), 0);
        let cat = imp.catalogue.lock().unwrap();
        let all = cat.since(0, 10).unwrap();
        assert_eq!(all.len(), 1);
        let listing = &all[0].1;
        assert_eq!(listing.verify(), Ok(()));
        assert_eq!(listing.body.publisher, imp.share_key.public_key_hex());
        assert_eq!(listing.body.publisher_name, "damien");
        assert_eq!(listing.body.title, old.title);
    }
}
