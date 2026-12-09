//! Ce que la Boutique garde sur le disque, dans `data_dir/boutique/` :
//! articles connus, fonds installés, masques et logiciels que je partage.
//! Les règles d'acceptation d'un article (auteur, version, limites) sont ici.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use veldra_core::shop::revocation::Revocations;
use veldra_core::shop::{Form, Item};

/// Articles gardés par auteur, et en tout.
pub const PER_PUBLISHER: usize = 30;
pub const TOTAL: usize = 2_000;
/// Un article qu'aucun pair ne sert plus est oublié au bout de 30 jours,
/// sauf s'il est installé ou à moi.
const FORGET_AFTER: u64 = 30 * 86_400;
/// Liste de retrait des plugins, gardée telle que reçue (signée).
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
    /// Paquet de la version installée (vide pour un logiciel).
    #[serde(default)]
    pub package: String,
    #[serde(default)]
    pub mime: String,
    /// Plugin : permissions acceptées à l'installation.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permissions: Vec<String>,
    /// Le mode automatique a été choisi par l'utilisateur (un plugin
    /// installé avant ce réglage repasse en mises à jour manuelles).
    #[serde(default)]
    #[serde(rename = "auto_choisi")]
    pub auto_chosen: bool,
    /// Taille du paquet et version affichée, pour montrer ce qu'une mise à
    /// jour change.
    #[serde(default)]
    pub size: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub software_version: String,
    /// Dernière version d'une mise à jour de plugin déjà signalée.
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

/// Logiciel publié depuis ce PC : son dossier est partagé en lecture seule.
#[derive(Clone, Serialize, Deserialize)]
pub struct MySoftware {
    pub path: PathBuf,
    pub info_hash: String,
}

pub struct Store {
    dir: PathBuf,
    /// Ma clé de partage (hex).
    pub me: String,
    pub articles: BTreeMap<String, Stored>,
    pub installed: BTreeMap<String, Installed>,
    pub masks: Masks,
    pub software: BTreeMap<String, MySoftware>,
    /// Dernière liste de retrait des plugins (signature vérifiée).
    pub revocations: Option<Revocations>,
}

/// Contenu à écrire, préparé sous le verrou et écrit après.
pub struct Snapshot(Vec<(PathBuf, Vec<u8>)>);

impl Snapshot {
    pub fn write(self) {
        for (path, raw) in self.0 {
            if let Err(e) = veldra_core::fsutil::write_private(&path, &raw) {
                eprintln!("boutique : enregistrement impossible ({e})");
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
        // Un fichier abîmé ou modifié à la main ne fait rien entrer d'invalide.
        let articles: BTreeMap<String, Stored> = articles
            .into_iter()
            .filter(|(id, s)| &s.item.body.id == id && s.item.verify())
            .collect();
        let mut installed: BTreeMap<String, Installed> = read(&dir.join("installes.json"));
        // Les plugins se mettent à jour à la main, sauf choix contraire de
        // l'utilisateur (avant, le mode automatique était mis d'office).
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

    /// Raison du retrait de cette version d'un article, s'il est retiré.
    pub fn revoked(&self, id: &str, version: u32) -> Option<String> {
        self.revocations
            .as_ref()?
            .reason(id, version)
            .map(str::to_owned)
    }

    /// Garde une liste de retrait plus récente que la nôtre (déjà vérifiée).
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

    /// Faut-il demander cet article au pair qui l'annonce ?
    pub fn wants(&self, id: &str, version: u32, published_at: u64) -> bool {
        match self.articles.get(id) {
            Some(s) => newer(version, published_at, &s.item),
            None => self.articles.len() < TOTAL,
        }
    }

    /// Range un article reçu ou publié. `Ok(true)` s'il est nouveau ou plus
    /// récent que celui qu'on avait.
    pub fn accept(&mut self, item: Item, now: u64) -> Result<bool, &'static str> {
        if !item.verify() {
            return Err("article invalide");
        }
        let b = &item.body;
        if let Some(old) = self.articles.get_mut(&b.id) {
            // Un identifiant appartient à la première clé qui l'a publié.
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

    /// Oublie les articles qu'on ne revoit plus ; renvoie leurs paquets.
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

    /// Un paquet encore utile : fond installé ou article à moi.
    pub fn is_used(&self, sha: &str) -> bool {
        self.installed.values().any(|i| i.package == sha)
            || self.articles.values().any(|s| {
                let item = &s.item;
                let keeps = self.installed.contains_key(&item.body.id) || self.is_mine(item);
                keeps && package_hashes(item).iter().any(|h| h == sha)
            })
    }

    /// Paquet servi aux pairs : il appartient à un article connu.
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

    /// Comme `snapshot`, sans la liste des articles (la plus lourde).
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

/// Paquets d'un article : le fichier du fond, ou les captures d'un logiciel.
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
        // Même version, plus ancienne ou identique : rien ne change.
        assert_eq!(s.accept(item(&alice, ID, 1, 50), 1), Ok(false));
        assert_eq!(s.accept(item(&alice, ID, 2, 10), 1), Ok(false));
        // Même numéro, plus récente : acceptée.
        assert_eq!(s.accept(item(&alice, ID, 2, 11), 1), Ok(true));
        assert_eq!(s.accept(item(&alice, ID, 3, 5), 1), Ok(true));
        // Quelqu'un d'autre ne peut pas reprendre l'identifiant.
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
