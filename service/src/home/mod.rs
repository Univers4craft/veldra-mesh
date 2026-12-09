//! Fonctions de l'accueil et du catalogue qui tournent en arrière-plan :
//! notifications, suivi de séries, saisons à compléter, objectifs de
//! partage, doublons et demandes. Un seul fil fait le tour toutes les
//! minutes ; les routes de l'API locale sont dans `api`.

pub mod alerts;
pub mod api;
pub mod channels;
pub mod duplicates;
pub mod episodes;
pub mod follows;
pub mod goals;
pub mod library;
pub mod notify;
pub mod public;
pub mod seasons;
pub mod show;
pub mod stats;
mod tmdb_extra;
pub mod wishes;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use veldra_core::settings::Settings;
use veldra_core::Identity;

use crate::catalogue::Readers;
use crate::shares::Shares;
use crate::torrent::info::TorrentInfo;
use crate::torrent::Engine;
use duplicates::Owned;

const EVERY: Duration = Duration::from_secs(60);
const FIRST_AFTER: Duration = Duration::from_secs(20);

pub struct Home {
    pub notices: Arc<notify::Notices>,
    pub follows: follows::Follows,
    pub channels: channels::Channels,
    pub alerts: alerts::Alerts,
    pub stats: stats::Stats,
    pub library: library::Library,
    pub goals: goals::Goals,
    pub wishes: wishes::Wishes,
    engine: Engine,
    readers: Readers,
    shares: Shares,
    settings: Arc<RwLock<Settings>>,
    rt: tokio::runtime::Handle,
    dir: PathBuf,
}

impl Home {
    pub fn start(
        dir: &Path,
        key: Identity,
        engine: Engine,
        readers: Readers,
        shares: Shares,
        settings: Arc<RwLock<Settings>>,
        rt: tokio::runtime::Handle,
    ) -> Arc<Self> {
        let home = Arc::new(Self {
            notices: notify::Notices::open(dir.join("notifications.json")),
            follows: follows::Follows::open(dir.join("suivis.json")),
            channels: channels::Channels::open(dir.join("chaines.json")),
            alerts: alerts::Alerts::open(dir.join("alertes.json")),
            stats: stats::Stats::open(dir.join("statistiques.json")),
            library: library::Library::open(
                dir.join("rangement.json"),
                dir.join("rangement-faits.json"),
            ),
            goals: goals::Goals::open(dir.join("objectifs.json")),
            wishes: wishes::Wishes::open(key, dir.join("demandes.json")),
            engine,
            readers,
            shares,
            settings,
            rt,
            dir: dir.to_owned(),
        });
        public::set(home.clone());
        let looping = home.clone();
        let _ = std::thread::Builder::new()
            .name("accueil".into())
            .spawn(move || {
                std::thread::sleep(FIRST_AFTER);
                let mut finished: Option<HashSet<String>> = None;
                loop {
                    looping.tick(&mut finished);
                    crate::disk_sleep::pause_blocking(EVERY);
                }
            });
        home
    }

    /// Le tour de chaque minute.
    fn tick(&self, finished: &mut Option<HashSet<String>>) {
        let items = self.engine.list();
        self.stats.tick(&items, crate::import::text::now());
        // Téléchargements finis depuis le dernier tour (pas au démarrage).
        let done: HashSet<String> = items
            .iter()
            .filter(|i| matches!(i.state, "termine" | "partage_fini"))
            .map(|i| i.id.clone())
            .collect();
        if let Some(before) = finished.as_ref() {
            let mut organized = false;
            for i in items
                .iter()
                .filter(|i| done.contains(&i.id) && !before.contains(&i.id))
            {
                notify::push("fini", &[("name", &i.name)], Some("#telechargements"));
                organized |= self.organize(i).is_some_and(|o| o.linked > 0);
            }
            if organized {
                self.refresh_media_server();
            }
        }
        *finished = Some(done);

        let live = self.live();
        let seeding = |id: &str| live.contains(id);
        let (reached, pause) = self.goals.tick(&items, &seeding, EVERY.as_secs());
        for (id, name) in reached {
            if pause {
                let _ = self.engine.pause(&id);
            }
            let kind = if pause { "objectif_pause" } else { "objectif" };
            notify::push(kind, &[("name", &name)], Some("app:goals"));
        }

        let (found, fulfilled, published, alerted) = {
            let cat = self.readers.heavy();
            let now = crate::import::text::now();
            (
                self.follows.check(&cat),
                self.wishes.fulfilled(&cat),
                self.channels.check(&cat, now),
                self.alerts.check(&cat, now),
            )
        };
        for (words, n, listing) in alerted {
            let kind = if n == 1 { "alerte" } else { "alerte_n" };
            notify::push(
                kind,
                &[("words", &words), ("n", &n.to_string())],
                Some(&format!("fiche:{listing}")),
            );
        }
        for (name, n, listing) in published {
            let link = listing.map_or_else(|| "#chaines".to_owned(), |f| format!("fiche:{f}"));
            let kind = if n == 1 { "chaine" } else { "chaine_n" };
            notify::push(kind, &[("name", &name), ("n", &n.to_string())], Some(&link));
        }
        for (title, episode, listing) in &found.notices {
            notify::push(
                "episode",
                &[("title", title), ("episode", episode)],
                Some(&format!("fiche:{listing}")),
            );
        }
        for listing in &found.downloads {
            self.download(listing);
        }
        for (title, listing) in fulfilled {
            notify::push(
                "demande_dispo",
                &[("title", &title)],
                Some(&format!("fiche:{listing}")),
            );
        }
        self.refresh_seasons();
    }

    /// Lance le téléchargement d'une fiche du catalogue.
    pub fn download(&self, listing: &str) -> bool {
        let magnet = self.readers.get().magnet_of(listing).ok().flatten();
        let Some(magnet) = magnet else {
            return false;
        };
        let settings = match self.settings.read() {
            Ok(s) => s.clone(),
            Err(_) => return false,
        };
        self.engine.add_magnet(&magnet, &settings).is_ok()
    }

    /// Torrents qui partagent en ce moment (ni en pause, ni en erreur).
    fn live(&self) -> HashSet<String> {
        self.engine
            .downloads()
            .into_iter()
            .filter(|(_, h)| h.stats().live.is_some())
            .map(|(id, _)| id)
            .collect()
    }

    /// Fiche TMDB des séries suivies (si une clé est enregistrée).
    fn refresh_seasons(&self) {
        let works = self.follows.needing_show();
        if works.is_empty() {
            return;
        }
        let Some(tmdb) = crate::tmdb::Tmdb::from_keychain() else {
            return;
        };
        for work in works {
            let show = self.rt.block_on(show::fetch(&tmdb, &work, &self.dir)).ok();
            self.follows.set_show(&work, show);
        }
    }

    /// Image de fond d'une série suivie, si on l'a.
    /// Range un téléchargement fini (Réglages › Téléchargements), si le
    /// rangement est activé et qu'il ne l'a pas déjà été.
    pub fn organize(&self, item: &TorrentInfo) -> Option<library::Outcome> {
        if !self.library.config().enabled || self.library.is_done(&item.id) {
            return None;
        }
        let files: Vec<(String, u64)> = self
            .engine
            .files(&item.id)
            .ok()?
            .into_iter()
            .map(|f| (f.path, f.size))
            .collect();
        let meta = self.library_meta(&item.id, &item.name);
        let download_dir = self.settings.read().map(|s| s.download_dir.clone()).ok()?;
        let out = self.library.organize(
            &item.id,
            Path::new(&item.folder),
            &files,
            &meta,
            &download_dir,
            crate::import::text::now(),
        );
        if !out.failed.is_empty() {
            eprintln!("rangement incomplet de {} : {:?}", item.name, out.failed);
            notify::push(
                "rangement_echec",
                &[("name", &item.name)],
                Some("#reglages"),
            );
        }
        Some(out)
    }

    /// Titre, année, saison… d'un téléchargement : sa fiche au catalogue,
    /// sinon son nom de torrent.
    pub fn library_meta(&self, hash: &str, name: &str) -> library::Meta {
        let from_name = library::Meta::from_name(name);
        let cat = self.readers.get();
        let Some(body) = cat
            .by_hash(hash)
            .ok()
            .flatten()
            .and_then(|id| cat.get(&id).ok().flatten())
            .map(|d| d.listing.body)
        else {
            return from_name;
        };
        let torrent = body.details.get("torrent").map_or(name, String::as_str);
        let r = crate::release_name::parse(torrent);
        library::Meta {
            category: body.category.as_str().to_owned(),
            title: body.title.clone(),
            year: body.year.or(r.year),
            season: r.season,
            episode: r.episode,
            artist: body.details.get("artiste").cloned(),
            album: Some(body.title.clone()),
            author: body.details.get("auteur").cloned(),
        }
    }

    /// Prévient Jellyfin ou Plex, si c'est demandé (sans attendre).
    pub fn refresh_media_server(&self) {
        if !self.library.config().server.enabled {
            return;
        }
        if let Err(e) = self.rt.block_on(self.library.refresh_server()) {
            eprintln!("serveur multimédia non prévenu : {e}");
        }
    }

    pub fn backdrop(&self, work: &str) -> Option<Vec<u8>> {
        std::fs::read(show::backdrop_file(&self.dir, work)?).ok()
    }

    /// Ce que l'utilisateur possède : téléchargements et partages, avec
    /// l'œuvre TMDB de leur fiche quand on la connaît.
    pub fn owned(&self) -> Vec<Owned> {
        let mut list: Vec<Owned> = self
            .engine
            .list()
            .into_iter()
            .filter(|i| i.total_bytes > 0)
            .map(|i| Owned {
                kind: "telechargement",
                id: i.id,
                name: i.name,
                size_bytes: i.total_bytes,
                folder: i.folder,
                work: None,
            })
            .collect();
        list.extend(
            self.shares
                .list()
                .into_iter()
                .filter(|s| !s.info_hash.is_empty())
                .map(|s| Owned {
                    kind: "partage",
                    id: s.info_hash.clone(),
                    name: crate::shares::folder_name(&s.path),
                    size_bytes: s.total_bytes,
                    folder: s.path.to_string_lossy().into_owned(),
                    work: None,
                }),
        );
        let cat = self.readers.heavy();
        for item in &mut list {
            item.work = cat
                .by_hash(&item.id)
                .ok()
                .flatten()
                .and_then(|listing| cat.work_of(&listing).ok().flatten());
        }
        list
    }

    /// Épisodes possédés de chaque série (« S01E02 », « S02 »).
    pub fn owned_episodes(owned: &[Owned]) -> BTreeMap<String, BTreeSet<String>> {
        let mut map: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for item in owned {
            if let (Some(work), Some(key)) = (&item.work, episodes::key_of(&item.name)) {
                map.entry(work.clone()).or_default().insert(key);
            }
        }
        map
    }
}

/// Écrit un fichier d'état en passant par un fichier temporaire : un arrêt
/// brutal ne laisse jamais un fichier à moitié écrit.
pub(crate) fn write_file(path: &Path, bytes: &[u8]) {
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() && std::fs::rename(&tmp, path).is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
}
