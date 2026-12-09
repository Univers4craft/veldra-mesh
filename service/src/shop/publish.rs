//! Publication d'un article depuis ce PC, signé avec la clé de partage.
//!
//! Un fond arrive en base 64 dans la requête. Un logiciel est un fichier ou
//! un dossier de ce PC : on en fabrique le torrent, partagé en lecture seule
//! comme Mes partages, et l'article porte son magnet.

use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use veldra_core::shop::{
    check_package, is_hex, new_id, sniff, Form, Item, ItemBody, MAX_PUBLISHER_NAME, MAX_SCREENSHOTS,
};

use super::store::MySoftware;
use super::{Installed, Shop};
use crate::import::text::now;

#[derive(Deserialize)]
pub struct Publish {
    #[serde(default)]
    id: Option<String>,
    form: Form,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    mime: String,
    preview_b64: String,
    #[serde(default)]
    package_b64: Option<String>,
    /// Facultatif : sinon le pseudo d'un partage, ou « Anonyme ».
    #[serde(default)]
    publisher_name: Option<String>,
    // Logiciel seulement.
    #[serde(default)]
    path: Option<PathBuf>,
    #[serde(default)]
    screenshots_b64: Vec<String>,
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    software_version: String,
    #[serde(default)]
    content_sha256: Option<String>,
}

fn b64(value: &str) -> Result<Vec<u8>, String> {
    base64::engine::general_purpose::STANDARD
        .decode(value.trim())
        .map_err(|_| "Fichier mal transmis.".to_owned())
}

fn sha256(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

impl Shop {
    /// Publie un article (nouvelle version si `id` est à moi) et le renvoie
    /// signé. Pour un logiciel, attend la fabrication du torrent.
    pub fn publish(self: &Arc<Self>, p: Publish) -> Result<Item, String> {
        let (id, version) = self.next_version(p.id.as_deref(), p.form)?;
        let mut body = ItemBody {
            id,
            form: p.form,
            name: p.name.trim().to_owned(),
            description: p.description.replace('\r', ""),
            tags: p
                .tags
                .iter()
                .map(|t| t.trim().to_owned())
                .filter(|t| !t.is_empty())
                .collect(),
            version,
            package_sha256: String::new(),
            package_size: 0,
            mime: String::new(),
            preview_hex: hex::encode(b64(&p.preview_b64)?),
            publisher: self.key.public_key_hex(),
            publisher_name: self.publisher_name(p.publisher_name.as_deref()),
            published_at: now(),
            magnet: None,
            platforms: Vec::new(),
            software_version: String::new(),
            content_sha256: None,
            screenshots: Vec::new(),
            permissions: Vec::new(),
        };
        let mut packages: Vec<(String, Vec<u8>)> = Vec::new();
        let mut seeded = None;
        if p.form == Form::Software {
            for shot in p.screenshots_b64.iter().take(MAX_SCREENSHOTS + 1) {
                let bytes = b64(shot)?;
                let mime = sniff(&bytes).unwrap_or_default();
                check_package(Form::Software, mime, &bytes)
                    .map_err(|_| "Capture refusée : PNG, JPEG ou WebP de 2 Mo au plus.")?;
                if body.screenshots.is_empty() {
                    body.package_sha256 = sha256(&bytes);
                    body.package_size = bytes.len() as u64;
                    body.mime = mime.to_owned();
                }
                body.screenshots.push(sha256(&bytes));
                packages.push((sha256(&bytes), bytes));
            }
            body.platforms = p.platforms;
            body.software_version = p.software_version.trim().to_owned();
            body.content_sha256 = p.content_sha256.filter(|h| !h.is_empty());
            // Contrôle complet avant de lire tout le dossier.
            body.magnet = Some("magnet:?xt=urn:btih:0".into());
            body.validate().map_err(str::to_owned)?;
            let path = p
                .path
                .ok_or("Choisissez le fichier ou le dossier à partager.")?;
            let (magnet, info_hash, content) = self.seed_software(&body.id, &path)?;
            body.magnet = Some(magnet);
            body.content_sha256 = body.content_sha256.or(content);
            seeded = Some(MySoftware { path, info_hash });
        } else {
            let bytes = b64(p.package_b64.as_deref().unwrap_or_default())?;
            check_package(p.form, &p.mime, &bytes).map_err(str::to_owned)?;
            if p.form == Form::Plugin {
                let manifest = super::plugins::manifest_of(&bytes)?;
                body.software_version = manifest.version;
                body.permissions = manifest.permissions;
            }
            body.package_sha256 = sha256(&bytes);
            body.package_size = bytes.len() as u64;
            body.mime = p.mime;
            packages.push((body.package_sha256.clone(), bytes));
        }
        let item = body.sign(&self.key).map_err(str::to_owned)?;
        for (sha, bytes) in &packages {
            veldra_core::fsutil::write_private(&self.package_path(sha), bytes)
                .map_err(|_| "Impossible d'enregistrer le fichier.")?;
        }
        let unused = {
            let mut store = self.store();
            store.accept(item.clone(), now()).map_err(str::to_owned)?;
            if let Some(mine) = seeded {
                store.software.insert(item.body.id.clone(), mine);
                None
            } else {
                let auto = store.installed.get(&item.body.id).map_or(true, |i| i.auto);
                let old = store
                    .installed
                    .insert(item.body.id.clone(), Installed::of(&item, auto));
                old.map(|o| o.package).filter(|p| !store.is_used(p))
            }
        };
        self.remove_packages(unused.into_iter().collect());
        self.save(true);
        Ok(item)
    }

    /// Identifiant et numéro de la version à publier.
    fn next_version(&self, id: Option<&str>, form: Form) -> Result<(String, u32), String> {
        let Some(id) = id.filter(|i| !i.is_empty()) else {
            return Ok((new_id(), 1));
        };
        let store = self.store();
        let old = store
            .get(id)
            .filter(|i| store.is_mine(i) && is_hex(id, 32))
            .ok_or("Cet article n'est pas à vous.")?;
        if (old.body.form == Form::Software) != (form == Form::Software)
            || (old.body.form == Form::Plugin) != (form == Form::Plugin)
        {
            return Err("Un article ne peut pas changer de genre (fond, logiciel, plugin).".into());
        }
        Ok((id.to_owned(), old.body.version + 1))
    }

    fn publisher_name(&self, asked: Option<&str>) -> String {
        let from_settings = || {
            let s = self.settings.read().ok()?;
            s.shares
                .iter()
                .map(|x| x.pseudo.clone())
                .chain(s.sources.custom.iter().map(|x| x.pseudo.clone()))
                .find(|p| !p.trim().is_empty())
        };
        let name = asked
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .map(str::to_owned)
            .or_else(from_settings)
            .unwrap_or_else(|| "Anonyme".into());
        name.chars()
            .filter(|c| !c.is_control())
            .take(MAX_PUBLISHER_NAME)
            .collect()
    }

    /// Fabrique et partage le torrent d'un logiciel. Renvoie le magnet,
    /// l'empreinte du torrent et, pour un fichier seul, son SHA-256.
    fn seed_software(
        &self,
        id: &str,
        path: &std::path::Path,
    ) -> Result<(String, String, Option<String>), String> {
        if !path.is_absolute() || !path.exists() {
            return Err("Ce fichier ou ce dossier n'existe pas.".into());
        }
        let engine = self.engine.as_ref().ok_or("Moteur torrent indisponible.")?;
        let progress = Arc::new(crate::maketorrent::Progress::default());
        let seeded = self
            .rt
            .block_on(engine.seed(path, progress))
            .map_err(|e| format!("Partage impossible : {e}"))?;
        let previous = self.store().software.get(id).map(|s| s.info_hash.clone());
        if let Some(old) = previous.filter(|h| *h != seeded.info_hash) {
            self.rt.block_on(engine.unseed(&old));
        }
        let content = path.is_file().then(|| file_sha256(path)).flatten();
        Ok((seeded.magnet, seeded.info_hash, content))
    }
}

fn file_sha256(path: &std::path::Path) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(hex::encode(hasher.finalize()))
}
