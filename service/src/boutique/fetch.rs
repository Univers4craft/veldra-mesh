//! Ce que la Boutique va chercher chez les pairs : la liste de leurs
//! articles, et les paquets à la demande (fonds, captures), vérifiés par
//! leur SHA-256, leur taille et leur signature binaire avant d'être gardés.

use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use veldra_core::boutique::plugin::{can_leak, read_manifest};
use veldra_core::boutique::{check_package, sniff, Form, Item, MAX_SCREENSHOT};

use super::{Boutique, Installed, Job};
use crate::import::text::now;

/// Articles demandés au plus à chaque pair et à chaque relevé.
const ARTICLES_PER_PULL: usize = 100;
const MAX_INDEX_BYTES: usize = 2 * 1024 * 1024;
const MAX_ARTICLE_BYTES: usize = 1024 * 1024;

/// Ligne de `GET /v1/boutique` : de quoi savoir s'il faut demander l'article.
#[derive(Serialize, Deserialize)]
pub struct IndexEntry {
    pub id: String,
    pub version: u32,
    pub published_at: u64,
}

impl Boutique {
    /// Relève les articles d'un pair (seulement ceux qui nous manquent).
    pub async fn pull_peer(&self, client: &reqwest::Client, peer: SocketAddrV4) {
        let url = format!("http://{peer}/v1/boutique");
        // Un pair d'une version plus ancienne répond 404 : rien à faire.
        let Ok(raw) = get_bytes(client, &url, MAX_INDEX_BYTES).await else {
            return;
        };
        let Ok(index) = serde_json::from_slice::<Vec<IndexEntry>>(&raw) else {
            return;
        };
        let wanted: Vec<String> = {
            let store = self.store();
            index
                .into_iter()
                .filter(|e| veldra_core::boutique::is_hex(&e.id, 32))
                .filter(|e| store.wants(&e.id, e.version, e.published_at))
                .map(|e| e.id)
                .take(ARTICLES_PER_PULL)
                .collect()
        };
        let mut received = Vec::new();
        for id in wanted {
            let url = format!("http://{peer}/v1/boutique/article/{id}");
            let Ok(raw) = get_bytes(client, &url, MAX_ARTICLE_BYTES).await else {
                continue;
            };
            if let Ok(item) = serde_json::from_slice::<Item>(&raw) {
                if item.body.id == id {
                    received.push(item);
                }
            }
        }
        let changed = {
            let mut store = self.store();
            let at = now();
            received
                .into_iter()
                .filter(|item| store.accept(item.clone(), at) == Ok(true))
                .count()
        };
        if changed > 0 {
            self.save(true);
        }
        self.pull_retraits(client, peer).await;
    }

    /// Après un relevé : oubli des vieux articles, mises à jour
    /// automatiques, et plugins dont une mise à jour attend l'accord.
    pub fn after_pull(self: &Arc<Self>) {
        self.check_retraits_github();
        let (gone, updates, waiting) = {
            let mut store = self.store();
            let gone = store.forget_old(now());
            let updates: Vec<String> = store
                .installed
                .iter()
                .filter(|(id, inst)| store.get(id).is_some_and(|i| auto_update(&store, i, inst)))
                .map(|(id, _)| id.clone())
                .collect();
            // Une mise à jour de plugin qui attend : signalée une fois par version.
            let waiting: Vec<(String, String, String)> = store
                .installed
                .iter()
                .filter_map(|(id, inst)| {
                    let i = store.get(id)?;
                    let b = &i.body;
                    (b.form == Form::Plugin
                        && b.version > inst.version
                        && b.version > inst.maj_signalee
                        && !updates.contains(id)
                        && store.revoked(id, b.version).is_none())
                    .then(|| (id.clone(), b.name.clone(), shown_version(i)))
                })
                .collect();
            for (id, _, _) in &waiting {
                let version = store.get(id).map(|i| i.body.version).unwrap_or_default();
                if let Some(inst) = store.installed.get_mut(id) {
                    inst.maj_signalee = version;
                }
            }
            (gone, updates, waiting)
        };
        self.remove_packages(gone);
        self.save(true);
        for id in updates {
            let _ = self.install(&id);
        }
        for (_, name, version) in waiting {
            crate::home::notify::push(
                "plugin_maj",
                &[("name", &name), ("version", &version)],
                Some("app:boutique"),
            );
        }
    }

    /// Installe (ou met à jour) un article ; le téléchargement se fait en
    /// arrière-plan.
    pub fn install(self: &Arc<Self>, id: &str) -> Result<(), String> {
        let item = self
            .store()
            .get(id)
            .cloned()
            .ok_or("Article introuvable.")?;
        if item.body.form == Form::Logiciel {
            return self.install_software(&item);
        }
        if let Some(reason) = self.store().revoked(id, item.body.version) {
            return Err(retired_message(&reason));
        }
        if self.has_package(&item.body.package_sha256) {
            self.mark_installed(&item);
            return Ok(());
        }
        {
            let mut jobs = self.jobs();
            if matches!(jobs.get(id), Some(Job::Running)) {
                return Ok(());
            }
            jobs.insert(id.to_owned(), Job::Running);
        }
        let this = self.clone();
        self.rt.spawn(async move {
            let b = &item.body;
            let (form, mime, size) = (b.form, b.mime.clone(), b.package_size);
            let body = b.clone();
            let check = move |bytes: &[u8]| {
                bytes.len() as u64 == size
                    && check_package(form, &mime, bytes).is_ok()
                    && (form != Form::Plugin
                        || read_manifest(bytes).is_ok_and(|m| body.matches_plugin(&m)))
            };
            let result = this.fetch_package(&b.package_sha256, size, check).await;
            match result {
                Ok(()) => {
                    this.mark_installed(&item);
                    this.jobs().remove(&b.id);
                }
                Err(e) => {
                    this.jobs().insert(b.id.clone(), Job::Failed(e));
                }
            }
        });
        Ok(())
    }

    fn mark_installed(&self, item: &Item) {
        let unused = {
            let mut store = self.store();
            // Un fond se met à jour seul ; un plugin, seulement si
            // l'utilisateur l'a choisi (voir `auto_update`).
            let previous = store.installed.get(&item.body.id);
            let mut inst = Installed::of(
                item,
                previous.map_or(item.body.form != Form::Plugin, |i| i.auto),
            );
            inst.auto_choisi = previous.is_some_and(|i| i.auto_choisi);
            inst.maj_signalee = previous.map_or(0, |i| i.maj_signalee);
            let old = store.installed.insert(item.body.id.clone(), inst);
            old.map(|o| o.package)
                .filter(|p| !p.is_empty() && !store.is_used(p))
        };
        self.remove_packages(unused.into_iter().collect());
        self.save(false);
    }

    /// Un logiciel : son magnet va au moteur torrent, rien d'autre. Le
    /// fichier reçu n'est jamais ouvert, rendu exécutable ni lancé.
    fn install_software(&self, item: &Item) -> Result<(), String> {
        let engine = self.engine.as_ref().ok_or("Moteur torrent indisponible.")?;
        let magnet = item.body.magnet.as_deref().ok_or("Lien magnet absent.")?;
        let mut settings = self
            .settings
            .read()
            .map_err(|_| "Réglages illisibles.")?
            .clone();
        settings.download_dir = settings.download_dir.join("Boutique");
        engine
            .add_magnet(magnet, &settings)
            .map_err(|e| e.to_string())?;
        {
            let mut store = self.store();
            let auto = store.installed.get(&item.body.id).is_some_and(|i| i.auto);
            let mut inst = Installed::of(item, auto);
            inst.package.clear();
            inst.mime.clear();
            store.installed.insert(item.body.id.clone(), inst);
        }
        self.save(false);
        Ok(())
    }

    /// Lance le téléchargement des captures d'un logiciel qui manquent.
    pub fn fetch_screenshots(self: &Arc<Self>, id: &str) -> Result<(), &'static str> {
        let shots = self
            .store()
            .get(id)
            .ok_or("Article introuvable.")?
            .body
            .screenshots
            .clone();
        for sha in shots.into_iter().filter(|s| !self.has_package(s)) {
            let this = self.clone();
            self.rt.spawn(async move {
                let check = |bytes: &[u8]| {
                    matches!(
                        sniff(bytes),
                        Some("image/png" | "image/jpeg" | "image/webp")
                    )
                };
                let _ = this.fetch_package(&sha, MAX_SCREENSHOT, check).await;
            });
        }
        Ok(())
    }

    /// Cherche un paquet chez les pairs, le vérifie et le range.
    async fn fetch_package(
        &self,
        sha: &str,
        max: u64,
        check: impl Fn(&[u8]) -> bool,
    ) -> Result<(), String> {
        if !self
            .fetching
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(sha.to_owned())
        {
            return Err("Téléchargement déjà en cours.".into());
        }
        let result = self.fetch_from_peers(sha, max, check).await;
        self.fetching
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(sha);
        let bytes = result?;
        let path = self.package_path(sha);
        let saved =
            tokio::task::spawn_blocking(move || veldra_core::fsutil::write_private(&path, &bytes))
                .await;
        match saved {
            Ok(Ok(())) => Ok(()),
            _ => Err("Impossible d'enregistrer le fichier.".into()),
        }
    }

    async fn fetch_from_peers(
        &self,
        sha: &str,
        max: u64,
        check: impl Fn(&[u8]) -> bool,
    ) -> Result<Vec<u8>, String> {
        let client =
            crate::safe_http::peer_client(Duration::from_secs(600), Duration::from_secs(5))
                .map_err(|_| "Réseau indisponible.")?;
        for peer in self.candidates() {
            let url = format!("http://{peer}/v1/boutique/paquet/{sha}");
            let Ok(bytes) = get_bytes(&client, &url, max as usize).await else {
                continue;
            };
            if hex::encode(Sha256::digest(&bytes)) == sha && check(&bytes) {
                return Ok(bytes);
            }
        }
        Err("Aucun pair n'a ce fichier pour le moment.".into())
    }

    /// Pairs à qui demander un paquet. Les essais parlent à 127.0.0.1.
    fn candidates(&self) -> Vec<SocketAddrV4> {
        if cfg!(test) {
            return self.peers.read().map(|p| p.clone()).unwrap_or_default();
        }
        crate::peers::usable(&self.peers)
    }
}

/// Une mise à jour s'installe-t-elle sans demander ? Seulement en mode
/// automatique, pour une version non retirée ; et pour un plugin, si elle ne
/// demande rien de plus et que le plugin ne peut pas faire sortir les
/// données de l'utilisateur (internet + catalogue ou téléchargements).
fn auto_update(store: &super::store::Store, item: &Item, inst: &Installed) -> bool {
    let b = &item.body;
    if !inst.auto || b.version <= inst.version || store.revoked(&b.id, b.version).is_some() {
        return false;
    }
    if b.form != Form::Plugin {
        return true;
    }
    inst.auto_choisi
        && !can_leak(&b.permissions)
        && !can_leak(&inst.permissions)
        && b.permissions.iter().all(|p| inst.permissions.contains(p))
}

/// Version montrée à l'utilisateur : celle du créateur, sinon le numéro.
fn shown_version(item: &Item) -> String {
    let b = &item.body;
    if b.software_version.is_empty() {
        b.version.to_string()
    } else {
        b.software_version.clone()
    }
}

fn retired_message(reason: &str) -> String {
    if reason.is_empty() {
        "Cette version a été retirée de toutes les Veldra.".into()
    } else {
        format!("Cette version a été retirée de toutes les Veldra : {reason}")
    }
}

pub(super) async fn get_bytes(
    client: &reqwest::Client,
    url: &str,
    max: usize,
) -> anyhow::Result<Vec<u8>> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= max, "réponse trop lourde");
    }
    Ok(raw)
}
