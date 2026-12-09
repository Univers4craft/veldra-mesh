//! Import de vrais contenus dans le catalogue, d'après Réglages > Sources :
//! les œuvres libres d'Archive.org (source par défaut) et les sources que
//! l'utilisateur ajoute lui-même (collection Archive.org ou flux RSS de
//! torrents). Toutes les sources sont lues en parallèle.
//!
//! Les fiches sont signées par la clé d'import de ce PC (`import-key`) et
//! rangées avec leur origine : « archive » pour Archive.org, l'identifiant de
//! la source (« src1 »…) pour une source personnelle. Couper une source
//! retire ses fiches. Une même œuvre n'est jamais importée deux fois.

mod archive;
pub mod classify;
pub mod folder;

/// Un torrent de dossier vu vivant il y a moins d'une heure n'est pas
/// relevé de nouveau à la relecture du dossier (voir `crate::sante`).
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

/// Origine des fiches d'Archive.org (source par défaut).
pub const ARCHIVE: &str = "archive";
/// Requêtes simultanées vers un même site : rester poli.
const PARALLEL: usize = 4;

#[derive(Debug, Clone, Default, Serialize)]
pub struct ImportStatus {
    pub running: bool,
    pub imported: u32,
    pub last_error: Option<String>,
    pub finished_at: Option<u64>,
    /// Erreur de la dernière lecture, par source (origine).
    pub source_errors: std::collections::BTreeMap<String, String>,
    /// Dossiers de .torrent : torrents encore partagés à la dernière
    /// lecture complète, par source (les fiches de dossier ne disent pas de
    /// quel dossier elles viennent).
    pub folder_counts: std::collections::BTreeMap<String, u32>,
}

/// Une source à lire pendant un import.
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
    /// Dossier de .torrent de l'utilisateur (voir `folder`).
    Folder {
        origin: String,
        pseudo: String,
        dir: std::path::PathBuf,
        name: String,
        /// `None` : catégorie « Automatique ».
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
    /// Clé qui signe les fiches des torrents publics d'un dossier : ces
    /// fiches sont bien des publications de l'utilisateur.
    share_key: Arc<Identity>,
    rt: tokio::runtime::Handle,
    /// Réveille la recherche d'infos (TMDB) après un import.
    wake: Arc<tokio::sync::Notify>,
    /// Nœud DHT, pour savoir si les torrents d'un dossier ont encore des pairs.
    dht: folder::SharedDht,
    /// Augmente à chaque changement de sources ; un import lancé avant un
    /// changement s'arrête et n'ajoute plus rien (voir `cancelled`).
    generation: Arc<AtomicU64>,
    /// Génération de l'import en cours.
    running_generation: Arc<AtomicU64>,
    /// Sources à relire dès la fin de l'import en cours.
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

    /// Clé publique qui signe les publications de l'utilisateur.
    pub fn share_publisher(&self) -> String {
        self.share_key.public_key_hex()
    }

    /// Signe avec la clé de partage et range au catalogue une publication de
    /// l'utilisateur (origine « moi », transmise aux pairs), puis réveille la
    /// recherche d'infos. Renvoie l'identifiant de la fiche.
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

    /// Donne le nœud DHT, une fois démarré.
    pub fn set_dht(&self, dht: mainline::Dht) {
        let _ = self.dht.set(dht);
    }

    /// Nœud DHT partagé (vide tant qu'il n'a pas démarré).
    pub fn dht(&self) -> folder::SharedDht {
        self.dht.clone()
    }

    pub fn status(&self) -> ImportStatus {
        self.status.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Relit les sources seulement si la dernière lecture date de plus que la
    /// fréquence choisie, ou si une source active n'a encore aucune fiche.
    /// Au démarrage, le catalogue enregistré suffit.
    pub fn start_if_due(&self, sources: &CatalogueSources) {
        let status = self.status();
        let stale = due(status.finished_at, sources.refresh_secs());
        // Les fiches d'un dossier de .torrent sont publiées (origine « moi ») :
        // son compte de fiches dit s'il a déjà été lu. Sans lui, l'import
        // repartait à chaque démarrage et, long, ne finissait jamais.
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

    /// Compte, en arrière-plan, les fiches de chaque dossier de .torrent qui
    /// n'a pas encore de chiffre (avant sa première lecture complète) :
    /// empreintes du dossier présentes au catalogue.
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
                    // Une lecture complète a pu finir entre-temps : elle prime.
                    s.folder_counts
                        .entry(id)
                        .or_insert(u32::try_from(n).unwrap_or(u32::MAX));
                    save_folder_counts(&s.folder_counts);
                }
            }
        });
    }

    /// Lance un import de toutes les sources actives, sauf s'il en tourne déjà un.
    /// Une fois, au démarrage : les fiches d'import encore signées par la
    /// clé d'import (avant leur publication) sont re-signées par la clé de
    /// partage, avec le pseudo et un lien magnet nettoyé. Leur contenu (dont
    /// ce que TMDB y a ajouté) est gardé, et il n'en reste aucun doublon.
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
            // L'ancienne copie part dans tous les cas : une fiche qui ne
            // passe plus la validation sera relue à l'import suivant.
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
                // Relu juste après, avec ces sources-ci.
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
                // Échec complet (pas d'Internet) : on réessaiera plus tôt.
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

    /// Vrai si les sources ont changé depuis le lancement de l'import en
    /// cours : ce qu'il lit ne correspond plus aux réglages.
    fn cancelled(&self) -> bool {
        self.generation.load(Ordering::SeqCst) != self.running_generation.load(Ordering::SeqCst)
    }

    /// Applique un changement de sources : retire les fiches des sources
    /// coupées ou supprimées, puis importe celles qui viennent d'apparaître.
    pub fn sync(&self, old: &CatalogueSources, new: &CatalogueSources) {
        let (before, after) = (active_origins(old), active_origins(new));
        let changed = after.iter().any(|o| !before.contains(o)) || new.custom != old.custom;
        if changed || before != after {
            // L'import en cours (anciens réglages) s'arrête là.
            self.generation.fetch_add(1, Ordering::SeqCst);
        }
        if let Ok(cat) = self.catalogue.lock() {
            // Les fiches d'un dossier de .torrent ont l'origine « moi » (elles
            // sont publiées) : couper ou modifier un dossier les retire par
            // leur clé de source, sans toucher aux vrais partages.
            let folder_changed = old.custom.iter().any(|o| {
                o.kind == "dossier"
                    && o.enabled
                    && !new.custom.iter().any(|n| {
                        // Autre catégorie (« Automatique » comprise) : fiches refaites.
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
            // Une source modifiée (autre adresse) repart de zéro.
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
        // Archive.org met parfois plus de 30 s à répondre à une recherche.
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
                eprintln!("import : {}", errors.join(" ; "));
                Ok(())
            }
        }
    }

    /// `safe` : client réservé aux adresses venues d'autres utilisateurs.
    async fn run_job(
        &self,
        client: &reqwest::Client,
        safe: &reqwest::Client,
        job: Job,
    ) -> anyhow::Result<()> {
        let limit = Arc::new(Semaphore::new(PARALLEL));
        // Les imports sont publiés comme les partages : signés par la clé de
        // partage, qui figure donc comme éditeur.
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
                // Une adresse qui aurait pu être proposée par un autre
                // utilisateur ne doit mener qu'à des adresses publiques.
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

    /// Vérifie chaque torrent public du dossier sur le DHT : les vivants
    /// entrent (ou restent) au catalogue, les autres en sortent.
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
        // Pour télécharger depuis ces .torrent plutôt que par magnet.
        let paths: Vec<_> = found
            .iter()
            .map(|f| (f.hash.clone(), f.path.clone()))
            .collect();
        if let Err(e) =
            tokio::task::spawn_blocking(move || crate::torrent::local::remember(paths)).await?
        {
            eprintln!("import : index des .torrent locaux impossible ({e:#})");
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
                // Vu vivant il y a peu (par ce PC ou un autre Veldra) et
                // déjà au catalogue : pas besoin d'un nouveau relevé DHT.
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
                // Déjà au catalogue et toujours vivant : on garde la fiche (et
                // ce que TMDB ou le rangement y ont mis). En « Automatique »,
                // sa catégorie a pu être corrigée depuis (« Autre » rangée en
                // série) : la refaire changerait son identifiant à chaque
                // relecture du dossier, et la fiche affichée deviendrait
                // « introuvable ». Elle n'est refaite que si la catégorie
                // imposée au dossier a changé, ou si une fiche « Autre » est
                // désormais reconnue.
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

    /// Vrai si cette œuvre est déjà au catalogue (même source, même clé).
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

/// Origines des fiches des sources actives.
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

/// Vrai si aucune lecture n'a eu lieu ou si la dernière date de `secs`.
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
        eprintln!("import : enregistrement de la date impossible ({e})");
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

/// Pseudo de l'utilisateur pour signer ses publications : celui d'une de
/// ses sources (le client le renseigne à l'ajout), sinon « Anonyme ».
pub fn pseudo_of(sources: &CatalogueSources) -> String {
    sources
        .custom
        .iter()
        .map(|c| c.pseudo.trim())
        .find(|p| !p.is_empty())
        .unwrap_or("Anonyme")
        .to_owned()
}

/// Étiquette d'une fiche qui reste sur ce PC : torrent privé, ou lien qui
/// portait une clé personnelle (signe d'un tracker privé).
pub const PRIVATE_TAG: &str = "prive";

/// Prépare une fiche d'import pour la publication : l'éditeur affiché est
/// le pseudo de l'utilisateur, et le lien magnet ne garde que les trackers
/// ouverts. Une fiche dont le lien portait une clé personnelle est marquée
/// privée : elle reste au catalogue mais n'est pas transmise aux pairs.
/// Étiquette posée sur les fiches d'une source de contenu X : elle voyage
/// avec la fiche signée, et chaque Veldra qui masque le X la cache.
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

/// Lien magnet publiable : empreinte, nom et seulement les adresses dont on
/// est sûr qu'elles sont publiques (refus par défaut). Indique aussi si une
/// adresse retirée portait une clé personnelle.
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

/// Tracker ouvert : UDP, ou HTTP(S) sur « /announce » sans paramètre ni
/// segment de chemin qui ressemble à une passkey.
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

/// Adresse de fichier .torrent publique : Archive.org seulement.
fn is_public_host(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|u| {
        u.scheme() == "https"
            && !has_userinfo_or_fragment(&u)
            && u.query().is_none()
            && u.host_str()
                .is_some_and(|h| h == "archive.org" || h.ends_with(".archive.org"))
    })
}

/// Identifiant, mot de passe ou fragment dans l'adresse : traités comme
/// une clé personnelle.
fn has_userinfo_or_fragment(u: &reqwest::Url) -> bool {
    !u.username().is_empty() || u.password().is_some() || u.fragment().is_some()
}

/// Adresse qui porte une clé personnelle : paramètre connu, ou segment de
/// chemin qui ressemble à une passkey (longue suite de lettres et chiffres).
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

/// Lien magnet canonique : empreinte, nom, trackers et, en `xs`, l'adresse
/// d'un fichier .torrent quand la source en fournit un.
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

/// Empreinte BitTorrent v1 valable (40 caractères hexadécimaux).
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
        // Un vrai partage de l'utilisateur, même origine « moi ».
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
        // Éditeur = clé de partage mais signature par la clé d'import :
        // la fiche serait invalide (erreur corrigée dans `run_job`).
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
        // Identifiants ou fragment dans l'adresse : retirés et signalés.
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
        // Adresse illisible : retirée par défaut.
        let (clean, _) = public_magnet(&format!("magnet:?xt=urn:btih:{}&tr=%%%", "a".repeat(40)));
        assert!(!clean.contains("tr="));
        // Tracker ouvert sans clé : gardé, rien de privé.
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
        // Une seconde fois : plus rien à faire.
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
