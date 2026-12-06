//! Mes partages : chaque dossier choisi par l'utilisateur devient un torrent
//! partagé par le moteur intégré, avec une fiche signée au catalogue (origine
//! « moi »), transmise aux autres utilisateurs de Veldra Mesh.
//!
//! Le calcul des empreintes lit tout le dossier ; son résultat est gardé dans
//! `shares.json` pour ne pas tout relire à chaque démarrage.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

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
    /// Un autre utilisateur attend ce fichier (voir `wants`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wanted: bool,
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
        this
    }

    /// Lit les détails techniques du partage en arrière-plan, puis republie
    /// sa fiche.
    fn describe(&self, path: PathBuf, torrent: Option<PathBuf>) {
        let this = self.clone();
        self.rt.spawn(async move {
            let release = torrent
                .as_deref()
                .and_then(Path::file_stem)
                .map(|s| s.to_string_lossy().into_owned());
            let media = crate::mediainfo::describe(&path, release.as_deref()).await;
            let mut state = this.state.lock().unwrap_or_else(|e| e.into_inner());
            let Some(entry) = state.get_mut(&path) else {
                return;
            };
            entry.media = media;
            entry.media_tried = true;
            if let Some(share) = entry.published.clone() {
                let mut copy = entry.clone();
                this.publish(&mut copy, &share);
                *entry = copy;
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
        list
    }

    /// Note les partages qu'un autre utilisateur attend.
    pub fn set_wanted(&self, hashes: HashSet<String>) {
        *self.wanted.lock().unwrap_or_else(|e| e.into_inner()) = hashes;
    }

    /// Aligne les torrents et les fiches sur la liste des réglages.
    pub fn sync(&self, wanted: &[SharedFolder]) {
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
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
        let Some(entry) = state.get_mut(&share.path) else {
            return result.ok().map(|s| s.info_hash);
        };
        match result {
            Ok(seeded) => {
                if !entry.info_hash.is_empty() && entry.info_hash != seeded.info_hash {
                    if let Ok(cat) = self.catalogue.lock() {
                        let _ = cat.remove_source(&self.source_key(&entry.info_hash));
                    }
                }
                entry.status = "partage".into();
                entry.info_hash = seeded.info_hash;
                entry.magnet = seeded.magnet;
                entry.total_bytes = seeded.total_bytes;
                entry.error = None;
                entry.error_code = None;
                entry.media_tried = false;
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
            tmdb: String::new(),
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
}
