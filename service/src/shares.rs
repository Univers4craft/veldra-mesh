//! Mes partages : chaque dossier choisi par l'utilisateur devient un torrent
//! partagé par le moteur intégré, avec une fiche signée au catalogue (origine
//! « moi »), transmise aux autres utilisateurs de Veldra Mesh.
//!
//! Le calcul des empreintes lit tout le dossier ; son résultat est gardé dans
//! `shares.json` pour ne pas tout relire à chaque démarrage.
//!
//! Un dossier « bibliothèque » (des milliers de films, de séries…) n'est pas
//! un seul torrent : chacun de ses sous-dossiers (ou fichiers) devient son
//! propre partage, avec sa fiche, son affiche et sa catégorie. Le dossier est
//! relu régulièrement : un nouvel élément est partagé, un élément supprimé
//! est retiré. Les préparations passent quelques-unes à la fois.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use veldra_core::fiche::{Category, FicheBody, FORMAT_VERSION};
use veldra_core::sources::SharedFolder;
use veldra_core::{paths, Identity};

use crate::catalogue::Catalogue;
use crate::import::text::now;
use crate::maketorrent::Progress;
use crate::tmdb::{Found, Info};
use crate::torrent::Engine;

pub const ORIGIN: &str = "moi";
/// Code d'erreur d'un .torrent privé refusé.
const PRIVATE: &str = "prive";
/// Éléments partagés au plus par bibliothèque.
pub const MAX_LIBRARY_ITEMS: usize = 5_000;
/// Préparations (lecture complète des fichiers) menées en même temps.
const PARALLEL_PREPARE: usize = 2;
/// Lectures des détails techniques menées en même temps.
const PARALLEL_DESCRIBE: usize = 4;
/// Relecture des bibliothèques (nouveaux ou anciens éléments).
const RESCAN: Duration = Duration::from_secs(10 * 60);
/// Fichiers d'accompagnement ignorés à la racine d'une bibliothèque.
const SIDECARS: [&str; 12] = [
    "torrent", "nfo", "txt", "jpg", "jpeg", "png", "sfv", "url", "ini", "db", "part", "!qb",
];

/// Avancement d'une bibliothèque, pour Mes partages.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LibraryItems {
    /// Éléments trouvés dans le dossier.
    pub total: usize,
    pub shared: usize,
    pub preparing: usize,
    pub errors: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ShareState {
    pub path: PathBuf,
    /// « preparation », « partage » ou « erreur ».
    pub status: String,
    pub info_hash: String,
    pub magnet: String,
    pub total_bytes: u64,
    /// Octets déjà lus pendant la préparation (barre de progression).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub done_bytes: u64,
    pub error: Option<String>,
    /// Erreur connue, traduite par l'interface : « prive » pour un .torrent
    /// marqué privé (refusé).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_code: Option<String>,
    /// Fiche telle que publiée : un changement la fait republier.
    #[serde(default)]
    published: Option<SharedFolder>,
    /// Infos trouvées sur TMDB (affiche, résumé…), ajoutées à la fiche.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    info: Option<Info>,
    /// Vrai une fois la recherche TMDB faite, trouvée ou non.
    #[serde(default)]
    info_tried: bool,
    /// Détails techniques (qualité, audio, langues…) ajoutés à la fiche.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    media: BTreeMap<String, String>,
    /// Vrai une fois les détails techniques lus.
    #[serde(default)]
    media_tried: bool,
    /// Vrai une fois le .nfo cherché (il va dans `media`, voir `crate::nfo`).
    #[serde(default)]
    nfo_tried: bool,
    /// Un autre utilisateur attend ce fichier (voir `wants`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wanted: bool,
    /// Élément d'une bibliothèque : le dossier bibliothèque.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub library: Option<PathBuf>,
    /// Bibliothèque elle-même (jamais enregistré) : ses éléments.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub items: Option<LibraryItems>,
}

#[derive(Clone)]
pub struct Shares {
    engine: Engine,
    catalogue: Arc<Mutex<Catalogue>>,
    key: Arc<Identity>,
    rt: tokio::runtime::Handle,
    state: Arc<Mutex<BTreeMap<PathBuf, ShareState>>>,
    /// Avancement des préparations en cours, par dossier.
    progress: Arc<Mutex<BTreeMap<PathBuf, Arc<Progress>>>>,
    /// Réveille la recherche d'infos (TMDB) quand un partage est prêt.
    wake: Arc<tokio::sync::Notify>,
    /// Empreintes des partages que quelqu'un attend.
    wanted: Arc<Mutex<HashSet<String>>>,
    /// Liste des réglages, gardée pour relire les bibliothèques.
    config: Arc<Mutex<Vec<SharedFolder>>>,
    prepare_slots: Arc<tokio::sync::Semaphore>,
    describe_slots: Arc<tokio::sync::Semaphore>,
}

impl Shares {
    pub fn new(
        rt: tokio::runtime::Handle,
        engine: Engine,
        catalogue: Arc<Mutex<Catalogue>>,
        key: Identity,
        wake: Arc<tokio::sync::Notify>,
    ) -> Self {
        let saved: Vec<ShareState> = std::fs::read(state_file())
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        // Une préparation interrompue (arrêt du PC) ou ratée sera refaite ;
        // la fiche qu'elle remplaçait est retirée en attendant.
        let (state, unfinished): (Vec<ShareState>, Vec<ShareState>) =
            saved.into_iter().partition(|s| s.status == "partage");
        if let Ok(cat) = catalogue.lock() {
            for s in unfinished.iter().filter(|s| !s.info_hash.is_empty()) {
                let _ = cat.remove_source(&source_key(&key, &s.info_hash));
            }
        }
        let state: BTreeMap<PathBuf, ShareState> =
            state.into_iter().map(|s| (s.path.clone(), s)).collect();
        for s in state.values() {
            engine.protect(&s.info_hash);
        }
        let this = Self {
            engine,
            catalogue,
            key: Arc::new(key),
            rt,
            state: Arc::new(Mutex::new(state)),
            progress: Arc::default(),
            wake,
            wanted: Arc::default(),
            config: Arc::default(),
            prepare_slots: Arc::new(tokio::sync::Semaphore::new(PARALLEL_PREPARE)),
            describe_slots: Arc::new(tokio::sync::Semaphore::new(PARALLEL_DESCRIBE)),
        };
        // Partages d'une version précédente, sans détails techniques.
        let missing: Vec<(PathBuf, Option<PathBuf>)> = this
            .state
            .lock()
            .map(|s| {
                s.values()
                    .filter(|s| !s.media_tried)
                    .map(|s| {
                        (
                            s.path.clone(),
                            s.published.as_ref().and_then(|p| p.torrent.clone()),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();
        for (path, torrent) in missing {
            this.describe(path, torrent);
        }
        // Partages d'une version sans NFO : seulement le .nfo, sans tout relire.
        let without_nfo: Vec<PathBuf> = this
            .state
            .lock()
            .map(|s| {
                s.values()
                    .filter(|s| s.media_tried && !s.nfo_tried && s.items.is_none())
                    .map(|s| s.path.clone())
                    .collect()
            })
            .unwrap_or_default();
        if !without_nfo.is_empty() {
            this.read_nfos(without_nfo);
        }
        let rescan = this.clone();
        this.rt.spawn(async move {
            loop {
                crate::veille::pause(RESCAN).await;
                let config = rescan.config.lock().map(|c| c.clone()).unwrap_or_default();
                if !config.iter().any(|s| s.library) {
                    continue;
                }
                let this = rescan.clone();
                let _ = tokio::task::spawn_blocking(move || this.align(&config, false)).await;
            }
        });
        this
    }

    /// Lit les détails techniques du partage en arrière-plan, puis republie
    /// sa fiche.
    fn describe(&self, path: PathBuf, torrent: Option<PathBuf>) {
        let this = self.clone();
        self.rt.spawn(async move {
            let _slot = this.describe_slots.clone().acquire_owned().await;
            let release = torrent
                .as_deref()
                .and_then(Path::file_stem)
                .map(|s| s.to_string_lossy().into_owned());
            let mut media = crate::mediainfo::describe(&path, release.as_deref()).await;
            let nfo_path = path.clone();
            let nfo = tokio::task::spawn_blocking(move || crate::nfo::read(&nfo_path))
                .await
                .ok()
                .flatten();
            if let Some(text) = &nfo {
                crate::nfo::add_to(&mut media, text);
            }
            let mut state = this.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = state.get_mut(&path) else {
                return;
            };
            entry.media = media;
            entry.media_tried = true;
            entry.nfo_tried = true;
            if let Some(share) = entry.published.clone() {
                let mut copy = entry.clone();
                this.publish(&mut copy, &share);
                *entry = copy;
            }
            save(&state);
        });
    }

    /// Cherche le .nfo de partages déjà décrits, puis republie leur fiche.
    fn read_nfos(&self, paths: Vec<PathBuf>) {
        let this = self.clone();
        self.rt.spawn(async move {
            let found = tokio::task::spawn_blocking(move || {
                paths
                    .into_iter()
                    .map(|p| {
                        let text = crate::nfo::read(&p);
                        (p, text)
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            let mut state = this.state.lock().unwrap_or_else(|e| e.into_inner());
            for (path, text) in found {
                let Some(entry) = state.get_mut(&path) else {
                    continue;
                };
                entry.nfo_tried = true;
                let Some(text) = text else {
                    continue;
                };
                crate::nfo::add_to(&mut entry.media, &text);
                if let Some(share) = entry.published.clone() {
                    let mut copy = entry.clone();
                    this.publish(&mut copy, &share);
                    *entry = copy;
                }
            }
            save(&state);
        });
    }

    pub fn list(&self) -> Vec<ShareState> {
        let mut list: Vec<ShareState> = self
            .state
            .lock()
            .map(|s| s.values().cloned().collect())
            .unwrap_or_default();
        let progress = self.progress.lock().unwrap_or_else(|e| e.into_inner());
        for s in list.iter_mut().filter(|s| s.status == "preparation") {
            if let Some(p) = progress.get(&s.path) {
                (s.done_bytes, s.total_bytes) = p.get();
            }
        }
        let wanted = self.wanted.lock().unwrap_or_else(|e| e.into_inner());
        for s in &mut list {
            s.wanted = wanted.contains(&s.info_hash);
        }
        let config = self.config.lock().map(|c| c.clone()).unwrap_or_default();
        let libraries: Vec<ShareState> = config
            .iter()
            .filter(|c| c.library)
            .map(|lib| library_summary(&lib.path, &list))
            .collect();
        list.extend(libraries);
        list
    }

    /// Note les partages qu'un autre utilisateur attend.
    pub fn set_wanted(&self, hashes: HashSet<String>) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = hashes;
    }

    /// Aligne les torrents et les fiches sur la liste des réglages.
    pub fn sync(&self, wanted: &[SharedFolder]) {
        self.align(wanted, true);
    }

    /// Aligne sur `wanted`, bibliothèques dépliées en leurs éléments.
    /// `retry` : refait aussi les préparations en erreur (pas à chaque
    /// relecture, pour ne pas relire en boucle un élément illisible).
    fn align(&self, wanted: &[SharedFolder], retry: bool) {
        if let Ok(mut config) = self.config.lock() {
            *config = wanted.to_vec();
        }
        // Lecture des dossiers avant de verrouiller l'état : un disque
        // réseau peut être lent.
        let listed: Vec<(PathBuf, Option<Vec<PathBuf>>)> = wanted
            .iter()
            .filter(|w| w.library)
            .map(|w| (w.path.clone(), library_items(&w.path)))
            .collect();
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let (wanted, parents) = expand(wanted, &listed, &state);
        let wanted = wanted.as_slice();
        let gone: Vec<PathBuf> = state
            .keys()
            .filter(|p| !wanted.iter().any(|w| &w.path == *p))
            .cloned()
            .collect();
        for path in gone {
            if let Some(old) = state.remove(&path) {
                self.withdraw(&old);
            }
        }
        for share in wanted {
            // .torrent privé (choisi avant que Veldra Mesh les refuse) : le
            // partage public qui en venait est retiré.
            if share
                .torrent
                .as_deref()
                .is_some_and(crate::torrent::existing::file_is_private)
            {
                if let Some(old) = state.get(&share.path) {
                    if old.error_code.as_deref() == Some(PRIVATE) {
                        continue;
                    }
                    self.withdraw(old);
                }
                state.insert(
                    share.path.clone(),
                    ShareState {
                        path: share.path.clone(),
                        status: "erreur".into(),
                        error: Some(crate::torrent::existing::PrivateTorrent.to_string()),
                        error_code: Some(PRIVATE.into()),
                        ..Default::default()
                    },
                );
                continue;
            }
            match state.get(&share.path) {
                Some(s) if s.status == "preparation" => {}
                Some(s) if !retry && s.status == "erreur" => {}
                Some(s)
                    if s.status == "partage"
                        && self.engine.has(&s.info_hash)
                        && s.published.as_ref() == Some(share) => {}
                // Autre .torrent choisi : on repart de zéro avec celui-là.
                Some(s)
                    if s.published
                        .as_ref()
                        .is_some_and(|p| p.torrent != share.torrent) =>
                {
                    if let Ok(cat) = self.catalogue.lock() {
                        let _ = cat.remove_source(&self.source_key(&s.info_hash));
                    }
                    let old = s.info_hash.clone();
                    state.insert(
                        share.path.clone(),
                        ShareState {
                            path: share.path.clone(),
                            status: "preparation".into(),
                            ..Default::default()
                        },
                    );
                    self.prepare(share.clone(), Some(old));
                }
                Some(s) if s.status == "partage" && self.engine.has(&s.info_hash) => {
                    let mut s = s.clone();
                    // Autre titre, catégorie ou œuvre choisie : les infos TMDB
                    // trouvées avant ne valent plus, on les recherche.
                    if s.published
                        .as_ref()
                        .is_some_and(|p| needs_new_info(p, share))
                    {
                        s.info = None;
                        s.info_tried = false;
                        self.wake.notify_one();
                    }
                    self.publish(&mut s, share);
                    state.insert(share.path.clone(), s);
                }
                _ => {
                    // L'empreinte d'avant reste notée : si la préparation
                    // échoue, retirer le partage retire encore sa fiche.
                    let previous = state
                        .get(&share.path)
                        .map(|s| s.info_hash.clone())
                        .unwrap_or_default();
                    state.insert(
                        share.path.clone(),
                        ShareState {
                            path: share.path.clone(),
                            status: "preparation".into(),
                            info_hash: previous,
                            ..Default::default()
                        },
                    );
                    self.prepare(share.clone(), None);
                }
            }
        }
        for (path, entry) in state.iter_mut() {
            entry.library = parents.get(path).cloned();
        }
        save(&state);
    }

    /// Crée le torrent en arrière-plan, puis publie la fiche. `replaces` :
    /// torrent précédent du dossier, retiré avant.
    fn prepare(&self, share: SharedFolder, replaces: Option<String>) {
        let this = self.clone();
        let progress = Arc::new(Progress::default());
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(share.path.clone(), progress.clone());
        self.rt.spawn(async move {
            // Une bibliothèque de mille films ne lance pas mille lectures.
            let _slot = this.prepare_slots.clone().acquire_owned().await;
            // Retiré pendant l'attente : rien à préparer.
            if !this
                .state
                .lock()
                .map(|s| s.contains_key(&share.path))
                .unwrap_or(false)
            {
                this.progress
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&share.path);
                return;
            }
            if let Some(old) = replaces.filter(|h| !h.is_empty()) {
                this.engine.unseed(&old).await;
            }
            let result = match &share.torrent {
                Some(file) => this.engine.seed_existing(&share.path, file, progress).await,
                None => this.engine.seed(&share.path, progress).await,
            };
            this.progress
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&share.path);
            let orphan = this.finish(&share, result);
            // Retiré pendant la préparation : on n'en garde rien.
            if let Some(hash) = orphan {
                this.engine.unseed(&hash).await;
            }
        });
    }

    /// Range le résultat de la préparation. Renvoie l'empreinte à retirer si
    /// le partage a été supprimé entre-temps.
    fn finish(
        &self,
        share: &SharedFolder,
        result: anyhow::Result<crate::torrent::Seeded>,
    ) -> Option<String> {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        // Empreinte d'avant, si aucun autre partage ne la porte.
        let previous = state
            .get(&share.path)
            .map(|s| s.info_hash.clone())
            .filter(|h| !h.is_empty())
            .filter(|h| {
                !state
                    .iter()
                    .any(|(p, s)| p != &share.path && &s.info_hash == h)
            });
        let Some(entry) = state.get_mut(&share.path) else {
            return result.ok().map(|s| s.info_hash);
        };
        match result {
            Ok(seeded) => {
                if !entry.info_hash.is_empty() && entry.info_hash != seeded.info_hash {
                    if let Ok(cat) = self.catalogue.lock() {
                        let _ = cat.remove_source(&self.source_key(&entry.info_hash));
                    }
                    // L'ancien torrent quitte aussi le moteur : resté dans sa
                    // session sans être un partage, il serait rechargé au
                    // prochain démarrage avec le stockage normal, qui recrée
                    // ou réécrit les fichiers du dossier partagé.
                    if let Some(old) = previous {
                        let engine = self.engine.clone();
                        self.rt.spawn(async move { engine.unseed(&old).await });
                    }
                }
                entry.status = "partage".into();
                entry.info_hash = seeded.info_hash;
                entry.magnet = seeded.magnet;
                entry.total_bytes = seeded.total_bytes;
                entry.error = None;
                entry.error_code = None;
                entry.media_tried = false;
                entry.nfo_tried = false;
                let mut copy = entry.clone();
                self.publish(&mut copy, share);
                *entry = copy;
                self.wake.notify_one();
                self.describe(share.path.clone(), share.torrent.clone());
            }
            Err(e) => {
                // Un partage en erreur n'est plus annoncé au catalogue.
                if !entry.info_hash.is_empty() {
                    if let Ok(cat) = self.catalogue.lock() {
                        let _ = cat.remove_source(&self.source_key(&entry.info_hash));
                    }
                }
                entry.status = "erreur".into();
                entry.error_code = e
                    .downcast_ref::<crate::torrent::existing::PrivateTorrent>()
                    .map(|_| PRIVATE.into());
                entry.error = Some(format!("{e:#}"));
            }
        }
        save(&state);
        None
    }

    /// Partages prêts dont les infos n'ont pas encore été cherchées.
    pub fn needing_info(&self) -> Vec<(SharedFolder, ShareState)> {
        let state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        state
            .values()
            .filter(|s| s.status == "partage" && !s.info_tried)
            .filter_map(|s| Some((s.published.clone()?, s.clone())))
            .collect()
    }

    /// Range le résultat de la recherche d'infos et republie la fiche.
    pub fn set_info(&self, path: &Path, found: Option<Found>) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        let Some(entry) = state.get_mut(path) else {
            return;
        };
        entry.info_tried = true;
        entry.info = found.map(Info::from);
        if let Some(share) = entry.published.clone() {
            if entry.info.is_some() {
                let mut copy = entry.clone();
                self.publish(&mut copy, &share);
                *entry = copy;
            }
        }
        save(&state);
    }

    fn publish(&self, state: &mut ShareState, share: &SharedFolder) {
        let Ok(cat) = self.catalogue.lock() else {
            return;
        };
        let _ = cat.remove_source(&self.source_key(&state.info_hash));
        let body = fiche_body(share, state, &self.key.public_key_hex());
        match body
            .sign(&self.key)
            .map_err(|e| e.to_string())
            .and_then(|f| cat.insert(&f, ORIGIN))
        {
            Ok(()) => {
                state.published = Some(share.clone());
                crate::arrivals::new_fiche();
            }
            Err(e) => state.error = Some(e),
        }
    }

    fn withdraw(&self, old: &ShareState) {
        if old.info_hash.is_empty() {
            return;
        }
        if let Ok(cat) = self.catalogue.lock() {
            let _ = cat.remove_source(&self.source_key(&old.info_hash));
        }
        let (engine, hash) = (self.engine.clone(), old.info_hash.clone());
        self.rt.spawn(async move { engine.unseed(&hash).await });
    }

    fn source_key(&self, hash: &str) -> String {
        source_key(&self.key, hash)
    }
}

/// Source de la fiche publiée pour le partage `hash`.
fn source_key(key: &Identity, hash: &str) -> String {
    format!("{}:partage:{hash}", key.public_key_hex())
}

fn fiche_body(share: &SharedFolder, state: &ShareState, publisher: &str) -> FicheBody {
    let mut body = base_body(share, state, publisher);
    if let Some(info) = &state.info {
        crate::enrich::apply(&mut body, &info.found());
    }
    // Les infos TMDB passent avant le NFO s'il faut faire de la place.
    crate::nfo::fit(&mut body.details);
    body
}

fn base_body(share: &SharedFolder, state: &ShareState, publisher: &str) -> FicheBody {
    let title = if share.title.is_empty() {
        folder_name(&share.path)
    } else {
        share.title.clone()
    };
    let category = Category::parse(&share.category).unwrap_or(Category::Autre);
    let mut external_ids = BTreeMap::from([("partage".to_owned(), state.info_hash.clone())]);
    // Œuvre choisie à la main : la fiche y est reliée tout de suite, même
    // sans clé TMDB (la demande correspondante passe en « Disponible »).
    if let Some((kind, id)) = veldra_core::sources::parse_tmdb_work(&share.tmdb) {
        if matches!(
            (kind, category),
            ("movie", Category::Film) | ("tv", Category::Serie)
        ) {
            external_ids.insert("tmdb".to_owned(), id.to_string());
        }
    }
    FicheBody {
        version: FORMAT_VERSION,
        category,
        title,
        year: None,
        description: share.description.clone(),
        tags: Vec::new(),
        details: state.media.clone(),
        external_ids,
        size_bytes: state.total_bytes,
        magnet: Some(state.magnet.clone()),
        image_hex: None,
        licence: "Non précisée".into(),
        publisher: publisher.to_owned(),
        publisher_name: if share.pseudo.is_empty() {
            "Anonyme".into()
        } else {
            share.pseudo.clone()
        },
        published_at: now(),
    }
}

/// Déplie les bibliothèques de `wanted` en leurs éléments (lus dans
/// `listed`). Un partage choisi à part l'emporte sur l'élément du même
/// chemin. Renvoie aussi, pour chaque élément, sa bibliothèque.
fn expand(
    wanted: &[SharedFolder],
    listed: &[(PathBuf, Option<Vec<PathBuf>>)],
    state: &BTreeMap<PathBuf, ShareState>,
) -> (Vec<SharedFolder>, BTreeMap<PathBuf, PathBuf>) {
    let mut out: Vec<SharedFolder> = wanted.iter().filter(|w| !w.library).cloned().collect();
    let mut seen: HashSet<PathBuf> = out.iter().map(|s| s.path.clone()).collect();
    let mut parents = BTreeMap::new();
    for lib in wanted.iter().filter(|w| w.library) {
        let items = listed
            .iter()
            .find(|(p, _)| p == &lib.path)
            .and_then(|(_, items)| items.clone());
        let items = match items {
            // Éléments choisis à la main : seuls ceux-là, même rangés dans
            // des sous-dossiers.
            Some(_) if !lib.items.is_empty() => lib
                .items
                .iter()
                .filter_map(|i| crate::pick::resolve(&lib.path, &i.name))
                .filter(|p| p.exists())
                .collect(),
            Some(items) => items,
            // Dossier injoignable (disque débranché, partage réseau coupé) :
            // ses éléments déjà connus restent, rien n'est retiré.
            None => state
                .values()
                .filter(|s| s.library.as_ref() == Some(&lib.path))
                .map(|s| s.path.clone())
                .collect(),
        };
        for path in items {
            // Chacun avec son type et son .torrent.
            let picked = lib
                .items
                .iter()
                .find(|i| crate::pick::resolve(&lib.path, &i.name).as_ref() == Some(&path));
            if !seen.insert(path.clone()) {
                continue;
            }
            parents.insert(path.clone(), lib.path.clone());
            out.push(SharedFolder {
                path,
                category: picked.map_or_else(|| lib.category.clone(), |i| i.category.clone()),
                title: String::new(),
                description: String::new(),
                pseudo: lib.pseudo.clone(),
                torrent: picked.and_then(|i| i.torrent.clone()),
                library: false,
                tmdb: String::new(),
                items: Vec::new(),
            });
        }
    }
    (out, parents)
}

/// Éléments d'une bibliothèque : ses sous-dossiers et ses fichiers, sans
/// les fichiers cachés ni ceux d'accompagnement (.nfo, .torrent, images…).
/// `None` si le dossier est illisible.
pub fn library_items(path: &Path) -> Option<Vec<PathBuf>> {
    let mut items: Vec<PathBuf> = std::fs::read_dir(path)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| {
            let name = e.file_name();
            let name = name.to_string_lossy();
            if name.starts_with('.') {
                return false;
            }
            let Ok(kind) = e.file_type() else {
                return false;
            };
            if kind.is_dir() {
                return true;
            }
            kind.is_file()
                && !Path::new(&*name)
                    .extension()
                    .map(|x| x.to_string_lossy().to_lowercase())
                    .is_some_and(|x| SIDECARS.contains(&x.as_str()))
        })
        .map(|e| e.path())
        .collect();
    items.sort();
    items.truncate(MAX_LIBRARY_ITEMS);
    Some(items)
}

/// État d'ensemble d'une bibliothèque, d'après ses éléments.
fn library_summary(path: &Path, list: &[ShareState]) -> ShareState {
    let children: Vec<&ShareState> = list
        .iter()
        .filter(|s| s.library.as_deref() == Some(path))
        .collect();
    let count = |status: &str| children.iter().filter(|c| c.status == status).count();
    let items = LibraryItems {
        total: children.len(),
        shared: count("partage"),
        preparing: count("preparation"),
        errors: count("erreur"),
    };
    let status = if items.preparing > 0 {
        "preparation"
    } else if items.total > 0 && items.errors == items.total {
        "erreur"
    } else {
        "partage"
    };
    ShareState {
        path: path.to_owned(),
        status: status.into(),
        total_bytes: children.iter().map(|c| c.total_bytes).sum(),
        wanted: children.iter().any(|c| c.wanted),
        items: Some(items),
        info_tried: true,
        media_tried: true,
        nfo_tried: true,
        ..Default::default()
    }
}

/// Ce qui sert à trouver l'œuvre TMDB d'un partage a changé.
fn needs_new_info(before: &SharedFolder, after: &SharedFolder) -> bool {
    before.title != after.title || before.category != after.category || before.tmdb != after.tmdb
}

pub fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Partage".into())
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

/// Torrents des partages enregistrés (empreinte, dossier de sortie du
/// moteur), à connaître avant que le moteur ne les recharge.
pub fn saved_torrents() -> Vec<(String, PathBuf)> {
    let saved: Vec<ShareState> = std::fs::read(state_file())
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default();
    saved
        .into_iter()
        .filter(|s| !s.info_hash.is_empty())
        .filter_map(|s| {
            let multi = !s.path.is_file();
            let folder = crate::torrent::readonly::output_folder(&s.path, multi)?;
            Some((s.info_hash, folder))
        })
        .collect()
}

fn state_file() -> PathBuf {
    paths::data_dir().join("shares.json")
}

fn save(state: &BTreeMap<PathBuf, ShareState>) {
    let list: Vec<&ShareState> = state.values().collect();
    if let Ok(json) = serde_json::to_vec_pretty(&list) {
        if let Err(e) = std::fs::write(state_file(), json) {
            eprintln!("partages : enregistrement impossible ({e})");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fiche_d_un_partage() {
        let share = SharedFolder {
            path: "/home/alice/Vidéos/Mon film".into(),
            category: "film".into(),
            title: String::new(),
            description: "Mon court métrage.".into(),
            pseudo: "alice".into(),
            torrent: None,
            library: false,
            tmdb: String::new(),
            items: Vec::new(),
        };
        let state = ShareState {
            info_hash: "ab".repeat(20),
            magnet: format!("magnet:?xt=urn:btih:{}", "ab".repeat(20)),
            total_bytes: 42,
            ..Default::default()
        };
        let id = Identity::generate();
        let body = fiche_body(&share, &state, &id.public_key_hex());
        assert_eq!(body.title, "Mon film");
        assert_eq!(body.publisher_name, "alice");
        assert!(!body.external_ids.contains_key("tmdb"));
        assert!(body.sign(&id).is_ok());

        // Avec un long NFO : découpé dans les détails, la fiche reste valide.
        let mut with_nfo = state.clone();
        crate::nfo::add_to(&mut with_nfo.media, &"██ NFO ██\n".repeat(900));
        let body = fiche_body(&share, &with_nfo, &id.public_key_hex());
        assert!(crate::nfo::from_details(&body.details)
            .unwrap()
            .starts_with("██ NFO ██"));
        assert!(body.sign(&id).is_ok());

        // Partage choisi pour répondre à une demande : relié à son œuvre.
        let linked = SharedFolder {
            tmdb: "movie:603".into(),
            ..share.clone()
        };
        let body = fiche_body(&linked, &state, &id.public_key_hex());
        assert_eq!(
            body.external_ids.get("tmdb").map(String::as_str),
            Some("603")
        );
        let wrong = SharedFolder {
            tmdb: "tv:1399".into(),
            ..share.clone()
        };
        assert!(!fiche_body(&wrong, &state, &id.public_key_hex())
            .external_ids
            .contains_key("tmdb"));
        assert!(needs_new_info(&share, &linked));
        assert!(!needs_new_info(
            &share,
            &SharedFolder {
                description: "Autre".into(),
                ..share.clone()
            }
        ));
    }

    fn lib(path: &str) -> SharedFolder {
        SharedFolder {
            path: path.into(),
            category: "film".into(),
            title: String::new(),
            description: String::new(),
            pseudo: "alice".into(),
            torrent: None,
            library: true,
            tmdb: String::new(),
            items: Vec::new(),
        }
    }

    #[test]
    fn une_bibliotheque_donne_un_partage_par_element() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join("Film A (2001)")).unwrap();
        std::fs::create_dir(dir.path().join("Film B (2002)")).unwrap();
        std::fs::create_dir(dir.path().join(".cache")).unwrap();
        std::fs::write(dir.path().join("Film C.mkv"), b"x").unwrap();
        std::fs::write(dir.path().join("Film C.nfo"), b"x").unwrap();
        std::fs::write(dir.path().join("Film A.torrent"), b"x").unwrap();
        let items = library_items(dir.path()).unwrap();
        let names: Vec<String> = items.iter().map(|p| folder_name(p)).collect();
        assert_eq!(names, ["Film A (2001)", "Film B (2002)", "Film C.mkv"]);

        let root = dir.path().to_str().unwrap();
        let mut own = lib(&format!("{root}/Film B (2002)"));
        own.library = false;
        own.title = "Mon titre".into();
        let wanted = vec![lib(root), own];
        let listed = vec![(dir.path().to_owned(), Some(items))];
        let (out, parents) = expand(&wanted, &listed, &BTreeMap::new());
        assert_eq!(out.len(), 3);
        // Le partage choisi à part garde son titre et n'appartient à aucune
        // bibliothèque.
        assert_eq!(out[0].title, "Mon titre");
        assert!(!parents.contains_key(&out[0].path));
        assert!(out.iter().all(|s| !s.library && s.pseudo == "alice"));
        assert_eq!(parents.len(), 2);
    }

    #[test]
    fn une_bibliotheque_choisie_ne_partage_que_sa_selection() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["Dune", "Séries/Fallout S02", "Hades II"] {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
        }
        let mut library = lib(dir.path().to_str().unwrap());
        library.items = vec![
            veldra_core::sources::PickedItem {
                name: "Séries/Fallout S02".into(),
                category: "serie".into(),
                torrent: Some("/t/fallout.torrent".into()),
            },
            veldra_core::sources::PickedItem {
                name: "Dune".into(),
                category: "film".into(),
                torrent: None,
            },
        ];
        let listed = vec![(dir.path().to_owned(), library_items(dir.path()))];
        let (out, parents) = expand(&[library], &listed, &BTreeMap::new());
        let names: Vec<String> = out.iter().map(|s| folder_name(&s.path)).collect();
        assert_eq!(names, ["Fallout S02", "Dune"]);
        assert_eq!(out[0].category, "serie");
        assert_eq!(
            out[0].torrent.as_deref(),
            Some(Path::new("/t/fallout.torrent"))
        );
        assert_eq!(parents.len(), 2);
    }

    #[test]
    fn une_bibliotheque_injoignable_garde_ses_elements() {
        let known = ShareState {
            path: "/disque/Films/Film A".into(),
            status: "partage".into(),
            library: Some("/disque/Films".into()),
            ..Default::default()
        };
        let state = BTreeMap::from([(known.path.clone(), known)]);
        let listed = vec![(PathBuf::from("/disque/Films"), None)];
        let (out, _) = expand(&[lib("/disque/Films")], &listed, &state);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].path, Path::new("/disque/Films/Film A"));
    }

    #[test]
    fn resume_d_une_bibliotheque() {
        let child = |name: &str, status: &str, bytes: u64| ShareState {
            path: PathBuf::from("/Films").join(name),
            status: status.into(),
            total_bytes: bytes,
            library: Some("/Films".into()),
            ..Default::default()
        };
        let list = vec![
            child("A", "partage", 10),
            child("B", "preparation", 0),
            child("C", "erreur", 0),
        ];
        let sum = library_summary(Path::new("/Films"), &list);
        assert_eq!(sum.status, "preparation");
        assert_eq!(sum.total_bytes, 10);
        let items = sum.items.unwrap();
        assert_eq!(
            (items.total, items.shared, items.preparing, items.errors),
            (3, 1, 1, 1)
        );
    }
}
