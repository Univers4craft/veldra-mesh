//! Shop: wallpapers (and software showcases) published by
//! users, see docs/SHOP.md.
//!
//! Signed articles circulate through the public peers server (`public`)
//! and are collected with the listings (`fetch::pull_peer`). A package is only
//! downloaded on a click (or for the automatic update of an already
//! installed wallpaper), then verified: SHA-256, size and binary signature.
//! A piece of software is never opened or run: its magnet is only
//! handed to the torrent engine.

pub mod api;
mod fetch;
pub mod plugins;
pub mod public;
mod publish;
mod revocations;
mod store;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use serde_json::{json, Value};
use veldra_core::settings::Settings;
use veldra_core::shop::{sniff, Form, Item};
use veldra_core::Identity;

use crate::peers::PeerList;
use crate::torrent::Engine;
use store::{Installed, Store};

/// Download of a wallpaper in progress or failed.
enum Job {
    Running,
    Failed(String),
}

pub struct Shop {
    dir: PathBuf,
    key: Arc<Identity>,
    store: Mutex<Store>,
    /// Per article: wallpaper download in progress or failed.
    jobs: Mutex<HashMap<String, Job>>,
    /// Packages being downloaded (wallpapers and screenshots).
    fetching: Mutex<HashSet<String>>,
    /// Only one write of the files at a time, always the most recent.
    saving: Mutex<()>,
    peers: PeerList,
    settings: Arc<RwLock<Settings>>,
    engine: Option<Engine>,
    rt: tokio::runtime::Handle,
    /// Packages being sent to peers right now (see `public`).
    serving: AtomicUsize,
    /// Last check of the revocation list on GitHub.
    revocations_checked: AtomicU64,
    /// Trials: publication keys accepted for the revocation list.
    #[cfg(test)]
    test_release_keys: RwLock<Vec<String>>,
}

impl Shop {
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
            revocations_checked: AtomicU64::new(0),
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

    /// Saves the state; `articles`: the list of articles has changed.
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

    /// Article as the list displays it: without thumbnail, with its state here.
    fn view(&self, store: &Store, jobs: &HashMap<String, Job>, item: &Item) -> Value {
        let id = &item.body.id;
        let installed = store.installed.get(id);
        let (state, error) = match (jobs.get(id), installed) {
            (Some(Job::Running), _) => ("telechargement", None),
            (Some(Job::Failed(e)), _) => ("erreur", Some(e.clone())),
            (None, Some(i)) if i.version < item.body.version => ("maj", None),
            (None, Some(_)) => ("installe", None),
            (None, None) => ("absent", None),
        };
        let mut v = serde_json::to_value(&item.body).unwrap_or_else(|_| json!({}));
        if let Some(map) = v.as_object_mut() {
            map.remove("preview_hex");
            map.insert("etat".into(), json!(state));
            map.insert(
                "installed_version".into(),
                json!(installed.map(|i| i.version)),
            );
            map.insert("auto".into(), json!(installed.is_some_and(|i| i.auto)));
            if let Some(i) = installed.filter(|_| item.body.form == Form::Plugin) {
                // What an update changes, shown before installing it.
                map.insert("installed_permissions".into(), json!(i.permissions));
                map.insert("installed_size".into(), json!(i.size));
                map.insert(
                    "installed_software_version".into(),
                    json!(i.software_version),
                );
            }
            if item.body.form == Form::Plugin {
                let leak = veldra_core::shop::plugin::can_leak(&item.body.permissions)
                    || installed
                        .is_some_and(|i| veldra_core::shop::plugin::can_leak(&i.permissions));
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

    /// Filtered list, most recent first. Without a kind: wallpapers only.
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
                None => !matches!(i.body.form, Form::Software | Form::Plugin),
            })
            .filter(|i| words.iter().all(|w| matches(i, w)))
            .collect();
        items.sort_by_key(|i| std::cmp::Reverse(i.body.published_at));
        items
            .into_iter()
            .map(|i| self.view(&store, &jobs, i))
            .collect()
    }

    /// Installed wallpapers, for Customize and the desktop.
    pub fn installed(&self) -> Vec<Value> {
        let store = self.store();
        store
            .installed
            .iter()
            .filter_map(|(id, inst)| Some((store.get(id)?, inst)))
            .filter(|(item, inst)| {
                !matches!(item.body.form, Form::Software | Form::Plugin)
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

    /// File of an installed wallpaper or one of mine, with its type.
    pub fn file(&self, id: &str) -> Option<(String, Vec<u8>)> {
        let (mime, sha) = {
            let store = self.store();
            let item = store.get(id)?;
            match store.installed.get(id) {
                Some(i) if !i.package.is_empty() => (i.mime.clone(), i.package.clone()),
                _ if store.is_mine(item)
                    && !matches!(item.body.form, Form::Software | Form::Plugin) =>
                {
                    (item.body.mime.clone(), item.body.package_sha256.clone())
                }
                _ => return None,
            }
        };
        Some((mime, std::fs::read(self.package_path(&sha)).ok()?))
    }

    /// n-th screenshot of a piece of software, if it has arrived.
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
                    && veldra_core::shop::plugin::can_leak(&item.body.permissions)
            });
            let inst = store
                .installed
                .get_mut(id)
                .ok_or("Ce fond n'est pas installé.")?;
            if auto && (leak || veldra_core::shop::plugin::can_leak(&inst.permissions)) {
                return Err("Ce plugin lit vos données et parle à internet : ses mises à jour attendent toujours votre accord.");
            }
            inst.auto = auto;
            inst.auto_chosen = true;
        }
        self.save(false);
        Ok(())
    }

    /// Uninstalls; the package stays if it is still useful (mine…).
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
                store.masks.authors.insert(key.to_owned());
            } else {
                store.masks.authors.remove(key);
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

/// Torrents of the software published from this PC, to give to the engine at
/// startup (folder opened read-only), like My shares.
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
            auto_chosen: false,
            size: item.body.package_size,
            software_version: item.body.software_version.clone(),
            update_reported: 0,
        }
    }
}

#[cfg(test)]
mod tests;
