//! What the Shop keeps on disk, in `data_dir/boutique/`:
//! known articles, installed wallpapers, masks and software that I share.
//! The acceptance rules of an article (author, version, limits) are here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veldra_core::shop::revocation::Revocations;
use veldra_core::shop::{Form, Item};

/// Articles kept per author, and in total.
pub const PER_PUBLISHER: usize = 30;
pub const TOTAL: usize = 2_000;
/// An article that no peer serves anymore is forgotten after 30 days,
/// unless it is installed or mine.
const FORGET_AFTER: u64 = 30 * 86_400;
/// Plugin revocation list, kept as received (signed).
const REVOCATIONS: &str = "retraits.json";

#[derive(Clone, Serialize, Deserialize)]
pub struct Stored {
    pub item: Item,
    pub seen_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Installed {
    pub version: u32,
    pub auto: bool,
    /// Package of the installed version (empty for software).
    #[serde(default)]
    pub package: String,
    #[serde(default)]
    pub mime: String,
    /// Plugin: permissions accepted at installation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Automatic mode was chosen by the user (a plugin
    /// installed before this setting goes back to manual updates).
    #[serde(default)]
    #[serde(rename = "auto_choisi")]
    pub auto_chosen: bool,
    /// Package size and displayed version, to show what an
    /// update changes.
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub software_version: String,
    /// Last version of a plugin update already reported.
    #[serde(default)]
    #[serde(rename = "maj_signalee")]
    pub update_reported: u32,
}

#[derive(Default, Serialize, Deserialize)]
pub struct Masks {
    #[serde(default)]
    pub articles: BTreeSet<String>,
    #[serde(default)]
    #[serde(rename = "auteurs")]
    pub authors: BTreeSet<String>,
}

/// Software published from this PC: its folder is shared read-only.
#[derive(Clone, Serialize, Deserialize)]
pub struct MySoftware {
    pub path: PathBuf,
    pub info_hash: String,
}

pub struct Store {
    dir: PathBuf,
    /// My share key (hex).
    pub me: String,
    pub articles: BTreeMap<String, Stored>,
    pub installed: BTreeMap<String, Installed>,
    pub masks: Masks,
    pub software: BTreeMap<String, MySoftware>,
    /// Last plugin revocation list (signature verified).
    pub revocations: Option<Revocations>,
}

/// Content to write, prepared under the lock and written after.
pub struct Snapshot(Vec<(PathBuf, Vec<u8>)>);

impl Snapshot {
    pub fn write(self) {
        for (path, raw) in self.0 {
            if let Err(e) = veldra_core::fsutil::write_private(&path, &raw) {
                eprintln!("shop: saving failed ({e})");
            }
        }
    }
}

fn read<T: serde::de::DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

impl Store {
    pub fn open(dir: &Path, me: String) -> Self {
        let articles: BTreeMap<String, Stored> = read(&dir.join("articles.json"));
        // A damaged or hand-modified file lets nothing invalid in.
        let articles: BTreeMap<String, Stored> = articles
            .into_iter()
            .filter(|(id, s)| &s.item.body.id == id && s.item.verify())
            .collect();
        let mut installed: BTreeMap<String, Installed> = read(&dir.join("installes.json"));
        // Plugins update by hand, unless the user chooses otherwise
        // (before, automatic mode was set by default).
        for (id, inst) in installed.iter_mut() {
            let plugin = articles
                .get(id)
                .is_some_and(|s: &Stored| s.item.body.form == Form::Plugin);
            if plugin && !inst.auto_chosen {
                inst.auto = false;
            }
        }
        let revocations = std::fs::read(dir.join(REVOCATIONS))
            .ok()
            .and_then(|raw| serde_json::from_slice::<Revocations>(&raw).ok())
            .filter(Revocations::verify);
        Self {
            dir: dir.to_owned(),
            me,
            articles,
            installed,
            masks: read(&dir.join("masques.json")),
            software: read_software(dir),
            revocations,
        }
    }

    /// Reason for the revocation of this version of an article, if it is revoked.
    pub fn revoked(&self, id: &str, version: u32) -> Option<String> {
        self.revocations
            .as_ref()?
            .reason(id, version)
            .map(str::to_owned)
    }

    /// Keeps a revocation list more recent than ours (already verified).
    pub fn accept_revocations(&mut self, list: Revocations) -> bool {
        let newer = self
            .revocations
            .as_ref()
            .map_or(true, |old| list.body.number > old.body.number);
        if newer {
            self.revocations = Some(list);
        }
        newer
    }

    pub fn is_mine(&self, item: &Item) -> bool {
        item.body.publisher == self.me
    }

    pub fn get(&self, id: &str) -> Option<&Item> {
        self.articles.get(id).map(|s| &s.item)
    }

    /// Should this article be requested from the peer that announces it?
    pub fn wants(&self, id: &str, version: u32, published_at: u64) -> bool {
        match self.articles.get(id) {
            Some(s) => newer(version, published_at, &s.item),
            None => self.articles.len() < TOTAL,
        }
    }

    /// Stores a received or published article. `Ok(true)` if it is new or more
    /// recent than the one we had.
    pub fn accept(&mut self, item: Item, now: u64) -> Result<bool, &'static str> {
        if !item.verify() {
            return Err("article invalide");
        }
        let b = &item.body;
        if let Some(old) = self.articles.get_mut(&b.id) {
            // An identifier belongs to the first key that published it.
            if old.item.body.publisher != b.publisher {
                return Err("cet article appartient à quelqu'un d'autre");
            }
            if !newer(b.version, b.published_at, &old.item) {
                if old.item == item {
                    old.seen_at = now;
                }
                return Ok(false);
            }
            *old = Stored { item, seen_at: now };
            return Ok(true);
        }
        let by_publisher = self
            .articles
            .values()
            .filter(|s| s.item.body.publisher == b.publisher)
            .count();
        if by_publisher >= PER_PUBLISHER {
            return Err("trop d'articles pour cet auteur");
        }
        if self.articles.len() >= TOTAL {
            return Err("la Boutique est pleine");
        }
        self.articles
            .insert(b.id.clone(), Stored { item, seen_at: now });
        Ok(true)
    }

    /// Forgets articles that are no longer seen; returns their packages.
    pub fn forget_old(&mut self, now: u64) -> Vec<String> {
        let old: Vec<String> = self
            .articles
            .iter()
            .filter(|(id, s)| {
                now.saturating_sub(s.seen_at) > FORGET_AFTER
                    && !self.installed.contains_key(*id)
                    && !self.is_mine(&s.item)
            })
            .map(|(id, _)| id.clone())
            .collect();
        let mut packages = Vec::new();
        for id in old {
            if let Some(s) = self.articles.remove(&id) {
                packages.extend(package_hashes(&s.item));
            }
        }
        packages.retain(|sha| !self.is_used(sha));
        packages
    }

    /// A package still useful: installed wallpaper or article of mine.
    pub fn is_used(&self, sha: &str) -> bool {
        self.installed.values().any(|i| i.package == sha)
            || self.articles.values().any(|s| {
                let item = &s.item;
                let keeps = self.installed.contains_key(&item.body.id) || self.is_mine(item);
                keeps && package_hashes(item).iter().any(|h| h == sha)
            })
    }

    /// Package served to peers: it belongs to a known article.
    pub fn is_listed(&self, sha: &str) -> bool {
        self.articles
            .values()
            .any(|s| package_hashes(&s.item).iter().any(|h| h == sha))
    }

    pub fn is_hidden(&self, item: &Item) -> bool {
        self.masks.articles.contains(&item.body.id) || self.author_hidden(item)
    }

    pub fn author_hidden(&self, item: &Item) -> bool {
        self.masks.authors.contains(&item.body.publisher)
    }

    pub fn snapshot(&self) -> Snapshot {
        let mut files = vec![
            (self.dir.join("articles.json"), json(&self.articles)),
            (self.dir.join("installes.json"), json(&self.installed)),
            (self.dir.join("masques.json"), json(&self.masks)),
            (self.dir.join("logiciels.json"), json(&self.software)),
        ];
        if let Some(list) = &self.revocations {
            files.push((self.dir.join(REVOCATIONS), json(list)));
        }
        Snapshot(files)
    }

    /// Like `snapshot`, without the list of articles (the heaviest).
    pub fn snapshot_light(&self) -> Snapshot {
        let mut snap = self.snapshot();
        snap.0.remove(0);
        snap
    }
}

pub fn read_software(dir: &Path) -> BTreeMap<String, MySoftware> {
    read(&dir.join("logiciels.json"))
}

fn json<T: Serialize>(value: &T) -> Vec<u8> {
    serde_json::to_vec(value).unwrap_or_default()
}

fn newer(version: u32, published_at: u64, old: &Item) -> bool {
    let o = &old.body;
    version > o.version || (version == o.version && published_at > o.published_at)
}

/// Packages of an article: the wallpaper file, or the screenshots of a software.
pub fn package_hashes(item: &Item) -> Vec<String> {
    let b = &item.body;
    let mut list = b.screenshots.clone();
    if !b.package_sha256.is_empty() && !list.contains(&b.package_sha256) {
        list.push(b.package_sha256.clone());
    }
    list
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::shop::{Form, ItemBody};
    use veldra_core::Identity;

    pub fn item(key: &Identity, id: &str, version: u32, at: u64) -> Item {
        ItemBody {
            id: id.into(),
            form: Form::Image,
            name: "Aurore".into(),
            description: String::new(),
            tags: Vec::new(),
            version,
            package_sha256: format!("{:064x}", u64::from(version) + at),
            package_size: 10,
            mime: "image/png".into(),
            preview_hex: "ffd8ff".into(),
            publisher: key.public_key_hex(),
            publisher_name: "alice".into(),
            published_at: at,
            magnet: None,
            platforms: Vec::new(),
            software_version: String::new(),
            content_sha256: None,
            screenshots: Vec::new(),
            permissions: Vec::new(),
        }
        .sign(key)
        .unwrap()
    }

    fn store() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path(), "00".repeat(32));
        (dir, s)
    }

    const ID: &str = "0123456789abcdef0123456789abcdef";

    #[test]
    fn versions_and_owner() {
        let (_d, mut s) = store();
        let (alice, eve) = (Identity::generate(), Identity::generate());
        assert_eq!(s.accept(item(&alice, ID, 2, 10), 1), Ok(true));
        // Same version, older or identical: nothing changes.
        assert_eq!(s.accept(item(&alice, ID, 1, 50), 1), Ok(false));
        assert_eq!(s.accept(item(&alice, ID, 2, 10), 1), Ok(false));
        // Same number, more recent: accepted.
        assert_eq!(s.accept(item(&alice, ID, 2, 11), 1), Ok(true));
        assert_eq!(s.accept(item(&alice, ID, 3, 5), 1), Ok(true));
        // Someone else cannot take over the identifier.
        assert!(s.accept(item(&eve, ID, 9, 99), 1).is_err());
        assert_eq!(s.get(ID).unwrap().body.version, 3);
        assert!(s.wants(ID, 4, 0));
        assert!(!s.wants(ID, 3, 5));
        let mut forged = item(&alice, ID, 7, 1);
        forged.body.version = 8;
        assert!(s.accept(forged, 1).is_err());
    }

    #[test]
    fn limit_per_author() {
        let (_d, mut s) = store();
        let alice = Identity::generate();
        for n in 0..PER_PUBLISHER {
            assert!(s
                .accept(item(&alice, &format!("{n:032x}"), 1, 1), 1)
                .is_ok());
        }
        assert!(s.accept(item(&alice, &"f".repeat(32), 1, 1), 1).is_err());
        assert!(s
            .accept(item(&Identity::generate(), &"f".repeat(32), 1, 1), 1)
            .is_ok());
    }

    #[test]
    fn forgetting_and_persistence() {
        let (dir, mut s) = store();
        let alice = Identity::generate();
        s.accept(item(&alice, ID, 1, 1), 1).unwrap();
        s.accept(item(&alice, &"e".repeat(32), 1, 2), 1).unwrap();
        let package = s.get(ID).unwrap().body.package_sha256.clone();
        s.installed.insert(
            ID.into(),
            Installed {
                version: 1,
                auto: true,
                package,
                mime: "image/png".into(),
                permissions: Vec::new(),
                auto_chosen: true,
                size: 10,
                software_version: String::new(),
                update_reported: 0,
            },
        );
        s.masks.authors.insert(alice.public_key_hex());
        s.snapshot().write();
        let mut again = Store::open(dir.path(), "00".repeat(32));
        assert_eq!(again.articles.len(), 2);
        assert!(again.is_hidden(again.get(ID).unwrap()));
        let gone = again.forget_old(FORGET_AFTER + 10);
        assert_eq!(again.articles.len(), 1);
        assert_eq!(gone.len(), 1);
        assert!(again.is_used(&again.get(ID).unwrap().body.package_sha256.clone()));
    }
}
