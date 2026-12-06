//! Boutique : fonds d'écran (et vitrines de logiciels) publiés par les
//! utilisateurs, voir docs/BOUTIQUE.md.
//!
//! Les articles signés circulent par le serveur public des pairs (`public`)
//! et sont relevés avec les fiches (`fetch::pull_peer`). Un paquet n'est
//! téléchargé que sur un clic (ou pour la mise à jour automatique d'un fond
//! déjà installé), puis vérifié : SHA-256, taille et signature binaire.
//! Un logiciel n'est jamais ouvert ni lancé : son magnet est seulement
//! confié au moteur torrent.

pub mod api;
mod fetch;
pub mod plugins;
pub mod public;
mod publish;
mod retraits;
mod store;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use serde_json::{json, Value};
use veldra_core::boutique::{sniff, Form, Item};
use veldra_core::settings::Settings;
use veldra_core::Identity;

use crate::peers::PeerList;
use crate::torrent::Engine;
use store::{Installed, Store};

/// Téléchargement d'un fond en cours ou raté.
enum Job {
    Running,
    Failed(String),
}

pub struct Boutique {
    dir: PathBuf,
    key: Arc<Identity>,
    store: Mutex<Store>,
    /// Par article : téléchargement du fond en cours ou raté.
    jobs: Mutex<HashMap<String, Job>>,
    /// Paquets en cours de téléchargement (fonds et captures).
    fetching: Mutex<HashSet<String>>,
    /// Une seule écriture des fichiers à la fois, toujours la plus récente.
    saving: Mutex<()>,
    peers: PeerList,
    settings: Arc<RwLock<Settings>>,
    engine: Option<Engine>,
    rt: tokio::runtime::Handle,
    /// Paquets envoyés aux pairs en ce moment (voir `public`).
    serving: AtomicUsize,
    /// Dernière consultation de la liste de retrait sur GitHub.
    retraits_checked: AtomicU64,
    /// Essais : clés de publication acceptées pour la liste de retrait.
    #[cfg(test)]
    test_release_keys: RwLock<Vec<String>>,
}

impl Boutique {
    pub fn new(
        dir: PathBuf,
        key: Identity,
        peers: PeerList,
        settings: Arc<RwLock<Settings>>,
        engine: Option<Engine>,
        rt: tokio::runtime::Handle,
    ) -> Arc<Self> {
        let store = Store::open(&dir, key.public_key_hex());
        if let Some(engine) = &engine {
            for s in store.software.values() {
                engine.protect(&s.info_hash);
            }
        }
        Arc::new(Self {
            dir,
            key: Arc::new(key),
            store: Mutex::new(store),
            jobs: Mutex::default(),
            fetching: Mutex::default(),
            saving: Mutex::default(),
            peers,
            settings,
            engine,
            rt,
            serving: AtomicUsize::new(0),
            retraits_checked: AtomicU64::new(0),
            #[cfg(test)]
            test_release_keys: RwLock::default(),
        })
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        self.store.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn jobs(&self) -> MutexGuard<'_, HashMap<String, Job>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Enregistre l'état ; `articles` : la liste des articles a changé.
    fn save(&self, articles: bool) {
        let _one = self.saving.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = {
            let store = self.store();
            if articles {
                store.snapshot()
            } else {
                store.snapshot_light()
            }
        };
        snapshot.write();
    }

    fn package_path(&self, sha: &str) -> PathBuf {
        self.dir.join("paquets").join(sha)
    }

    fn has_package(&self, sha: &str) -> bool {
        !sha.is_empty() && self.package_path(sha).is_file()
    }

    fn remove_packages(&self, list: Vec<String>) {
        for sha in list {
            let _ = std::fs::remove_file(self.package_path(&sha));
        }
    }

    /// Article tel que la liste l'affiche : sans vignette, avec son état ici.
    fn view(&self, store: &Store, jobs: &HashMap<String, Job>, item: &Item) -> Value {
        let id = &item.body.id;
        let installed = store.installed.get(id);
        let (etat, error) = match (jobs.get(id), installed) {
            (Some(Job::Running), _) => ("telechargement", None),
            (Some(Job::Failed(e)), _) => ("erreur", Some(e.clone())),
            (None, Some(i)) if i.version < item.body.version => ("maj", None),
            (None, Some(_)) => ("installe", None),
            (None, None) => ("absent", None),
        };
        let mut v = serde_json::to_value(&item.body).unwrap_or_else(|_| json!({}));
        if let Some(map) = v.as_object_mut() {
            map.remove("preview_hex");
            map.insert("etat".into(), json!(etat));
            map.insert(
                "installed_version".into(),
                json!(installed.map(|i| i.version)),
            );
            map.insert("auto".into(), json!(installed.is_some_and(|i| i.auto)));
            if let Some(i) = installed.filter(|_| item.body.form == Form::Plugin) {
                // Ce qu'une mise à jour change, montré avant de l'installer.
                map.insert("installed_permissions".into(), json!(i.permissions));
                map.insert("installed_size".into(), json!(i.size));
                map.insert(
                    "installed_software_version".into(),
                    json!(i.software_version),
                );
            }
            if item.body.form == Form::Plugin {
                let leak = veldra_core::boutique::plugin::can_leak(&item.body.permissions)
                    || installed
                        .is_some_and(|i| veldra_core::boutique::plugin::can_leak(&i.permissions));
                map.insert("auto_locked".into(), json!(leak));
                let version = installed.map_or(item.body.version, |i| i.version);
                if let Some(reason) = store.revoked(id, version) {
                    map.insert("revoked".into(), json!(reason));
                }
                if let Some(reason) = store.revoked(id, item.body.version) {
                    map.insert("latest_revoked".into(), json!(reason));
                }
            }
            map.insert("mine".into(), json!(store.is_mine(item)));
            map.insert("hidden".into(), json!(store.is_hidden(item)));
            map.insert("author_hidden".into(), json!(store.author_hidden(item)));
            if let Some(e) = error {
                map.insert("error".into(), json!(e));
            }
        }
        v
    }

    /// Liste filtrée, les plus récents d'abord. Sans forme : les fonds seuls.
    pub fn list(&self, form: Option<Form>, query: &str) -> Vec<Value> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let store = self.store();
        let jobs = self.jobs();
        let mut items: Vec<&Item> = store
            .articles
            .values()
            .map(|s| &s.item)
            .filter(|i| match form {
                Some(f) => i.body.form == f,
                None => !matches!(i.body.form, Form::Logiciel | Form::Plugin),
            })
            .filter(|i| words.iter().all(|w| matches(i, w)))
            .collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.body.published_at));
        items
            .into_iter()
            .map(|i| self.view(&store, &jobs, i))
            .collect()
    }

    /// Fonds installés, pour Personnaliser et le bureau.
    pub fn installed(&self) -> Vec<Value> {
        let store = self.store();
        store
            .installed
            .iter()
            .filter_map(|(id, inst)| Some((store.get(id)?, inst)))
            .filter(|(item, inst)| {
                !matches!(item.body.form, Form::Logiciel | Form::Plugin)
                    && self.has_package(&inst.package)
            })
            .map(|(item, inst)| {
                let b = &item.body;
                let mut v = json!({
                    "id": b.id,
                    "form": b.form,
                    "name": b.name,
                    "mime": inst.mime,
                    "version": inst.version,
                    "auto": inst.auto,
                    "publisher_name": b.publisher_name,
                });
                if b.form == Form::Scene {
                    let text = std::fs::read(self.package_path(&inst.package))
                        .ok()
                        .and_then(|raw| String::from_utf8(raw).ok());
                    v["scene_json"] = json!(text);
                }
                v
            })
            .collect()
    }

    pub fn preview(&self, id: &str) -> Option<String> {
        self.store().get(id).map(|i| i.body.preview_hex.clone())
    }

    /// Fichier d'un fond installé ou à moi, avec son type.
    pub fn file(&self, id: &str) -> Option<(String, Vec<u8>)> {
        let (mime, sha) = {
            let store = self.store();
            let item = store.get(id)?;
            match store.installed.get(id) {
                Some(i) if !i.package.is_empty() => (i.mime.clone(), i.package.clone()),
                _ if store.is_mine(item)
                    && !matches!(item.body.form, Form::Logiciel | Form::Plugin) =>
                {
                    (item.body.mime.clone(), item.body.package_sha256.clone())
                }
                _ => return None,
            }
        };
        Some((mime, std::fs::read(self.package_path(&sha)).ok()?))
    }

    /// n-ième capture d'un logiciel, si elle est arrivée.
    pub fn capture(&self, id: &str, n: usize) -> Option<(String, Vec<u8>)> {
        let sha = self.store().get(id)?.body.screenshots.get(n)?.clone();
        let bytes = std::fs::read(self.package_path(&sha)).ok()?;
        Some((sniff(&bytes)?.to_owned(), bytes))
    }

    pub fn set_auto(&self, id: &str, auto: bool) -> Result<(), &'static str> {
        {
            let mut store = self.store();
            let leak = store.get(id).is_some_and(|item| {
                item.body.form == Form::Plugin
                    && veldra_core::boutique::plugin::can_leak(&item.body.permissions)
            });
            let inst = store
                .installed
                .get_mut(id)
                .ok_or("Ce fond n'est pas installé.")?;
            if auto && (leak || veldra_core::boutique::plugin::can_leak(&inst.permissions)) {
                return Err("Ce plugin lit vos données et parle à internet : ses mises à jour attendent toujours votre accord.");
            }
            inst.auto = auto;
            inst.auto_choisi = true;
        }
        self.save(false);
        Ok(())
    }

    /// Désinstalle ; le paquet reste s'il est encore utile (à moi…).
    pub fn uninstall(&self, id: &str) -> Result<(), &'static str> {
        let unused = {
            let mut store = self.store();
            let old = store
                .installed
                .remove(id)
                .ok_or("Ce fond n'est pas installé.")?;
            (!old.package.is_empty() && !store.is_used(&old.package)).then_some(old.package)
        };
        self.jobs().remove(id);
        self.remove_packages(unused.into_iter().collect());
        self.save(false);
        Ok(())
    }

    pub fn hide(&self, id: &str, hidden: bool) -> Result<(), &'static str> {
        {
            let mut store = self.store();
            if store.get(id).is_none() {
                return Err("Article introuvable.");
            }
            if hidden {
                store.masks.articles.insert(id.to_owned());
            } else {
                store.masks.articles.remove(id);
            }
        }
        self.save(false);
        Ok(())
    }

    pub fn hide_author(&self, key: &str, hidden: bool) {
        {
            let mut store = self.store();
            if hidden {
                store.masks.auteurs.insert(key.to_owned());
            } else {
                store.masks.auteurs.remove(key);
            }
        }
        self.save(false);
    }
}

fn matches(item: &Item, word: &str) -> bool {
    let b = &item.body;
    [&b.name, &b.description, &b.publisher_name]
        .into_iter()
        .chain(b.tags.iter())
        .any(|t| t.to_lowercase().contains(word))
}

/// Torrents des logiciels publiés depuis ce PC, à donner au moteur au
/// démarrage (dossier ouvert en lecture seule), comme Mes partages.
pub fn saved_torrents(dir: &Path) -> Vec<(String, PathBuf)> {
    store::read_software(dir)
        .into_values()
        .filter_map(|s| {
            let folder = crate::torrent::readonly::output_folder(&s.path, !s.path.is_file())?;
            Some((s.info_hash, folder))
        })
        .collect()
}

pub fn dir() -> PathBuf {
    veldra_core::paths::data_dir().join("boutique")
}

impl Installed {
    fn of(item: &Item, auto: bool) -> Self {
        Self {
            version: item.body.version,
            auto,
            package: item.body.package_sha256.clone(),
            mime: item.body.mime.clone(),
            permissions: item.body.permissions.clone(),
            auto_choisi: false,
            size: item.body.package_size,
            software_version: item.body.software_version.clone(),
            maj_signalee: 0,
        }
    }
}

#[cfg(test)]
mod tests;
