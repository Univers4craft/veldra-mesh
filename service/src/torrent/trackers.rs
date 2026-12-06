//! Trackers ajoutés à la main par l'utilisateur à un torrent déjà en
//! partage ou en téléchargement (issue #62).
//!
//! - Toujours un geste de l'utilisateur, torrent par torrent : le logiciel
//!   n'ajoute jamais de tracker de lui-même.
//! - Les trackers ajoutés restent sur ce PC : ni le `.torrent` publié, ni la
//!   fiche, ni l'empreinte ne changent, et ils ne sont jamais transmis aux
//!   autres Veldra (une adresse d'annonce peut contenir une clé
//!   personnelle). La liste est gardée dans `trackers-perso.json`, lisible
//!   par le seul utilisateur.
//! - Le moteur ne sait pas changer les trackers d'un torrent en route : le
//!   torrent est retiré puis remis aussitôt, avec la même partie « info »,
//!   le même dossier, les mêmes fichiers choisis et le même état de pause.
//!   La reprise rapide évite de tout relire.
//! - Les torrents privés restent refusés (#6).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent};
use veldra_core::paths;

use super::scrape::{self, TrackerState};
use super::{parse_hash, Engine};

/// Trackers ajoutés au plus par torrent.
const MAX_PER_TORRENT: usize = 30;
/// Longueur maximale d'une adresse d'annonce.
const MAX_URL: usize = 1024;
const FILE: &str = "trackers-perso.json";

/// Trackers ajoutés, par empreinte (minuscules).
type Personal = BTreeMap<String, BTreeSet<String>>;

fn store() -> &'static Mutex<Personal> {
    static STORE: OnceLock<Mutex<Personal>> = OnceLock::new();
    STORE.get_or_init(|| {
        let found = std::fs::read(path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Mutex::new(found)
    })
}

fn path() -> PathBuf {
    paths::data_dir().join(FILE)
}

fn save(list: &Personal) {
    if let Ok(bytes) = serde_json::to_vec_pretty(list) {
        if let Err(e) = veldra_core::fsutil::write_private(&path(), &bytes) {
            eprintln!("trackers ajoutés : enregistrement impossible ({e})");
        }
    }
}

/// Adresse d'annonce acceptée (http, https ou udp), écrite comme le moteur
/// l'écrira. Une erreur lisible sinon.
pub fn normalize(url: &str) -> Result<String, String> {
    let url = url.trim();
    if url.is_empty() || url.len() > MAX_URL || url.chars().any(char::is_whitespace) {
        return Err(format!("Adresse de tracker invalide : {}", shorten(url)));
    }
    let parsed = url::Url::parse(url)
        .map_err(|_| format!("Adresse de tracker invalide : {}", shorten(url)))?;
    let ok = match parsed.scheme() {
        "http" | "https" => parsed.host_str().is_some(),
        "udp" => parsed.host_str().is_some() && parsed.port().is_some(),
        _ => false,
    };
    if !ok {
        return Err(format!(
            "Un tracker commence par http://, https:// ou udp:// (avec un port) : {}",
            shorten(url)
        ));
    }
    Ok(parsed.to_string())
}

fn shorten(url: &str) -> String {
    let mut s: String = url.chars().take(80).collect();
    if url.chars().count() > 80 {
        s.push('…');
    }
    s
}

/// Sépare un texte collé (une adresse par ligne, ou séparées par des
/// espaces ou des virgules).
pub fn split(text: &str) -> Vec<String> {
    text.split(|c: char| c.is_whitespace() || c == ',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

impl Engine {
    fn any_handle(&self, hash: &str) -> anyhow::Result<Arc<ManagedTorrent>> {
        self.session
            .get(TorrentIdOrHash::Hash(parse_hash(hash)?))
            .ok_or_else(|| anyhow::anyhow!("Torrent introuvable."))
    }

    /// Trackers du torrent, ceux ajoutés à la main marqués `personal`.
    pub fn trackers(&self, hash: &str) -> anyhow::Result<Vec<TrackerState>> {
        let h = self.any_handle(hash)?;
        let personal = store()
            .lock()
            .map(|s| s.get(&hash.to_lowercase()).cloned().unwrap_or_default())
            .unwrap_or_default();
        let mut list: Vec<TrackerState> = h
            .shared()
            .trackers
            .iter()
            .map(|u| TrackerState {
                url: u.to_string(),
                personal: personal.contains(u.as_str()),
                ..Default::default()
            })
            .collect();
        // Ceux du torrent d'abord, puis les ajoutés ; dans l'ordre alphabétique.
        list.sort_by(|a, b| a.personal.cmp(&b.personal).then(a.url.cmp(&b.url)));
        Ok(list)
    }

    /// Ajoute des trackers (texte collé : une adresse par ligne).
    pub fn add_trackers(&self, hash: &str, text: &str) -> anyhow::Result<Vec<TrackerState>> {
        let hash = hash.to_lowercase();
        let asked = split(text);
        anyhow::ensure!(!asked.is_empty(), "Collez au moins une adresse de tracker.");
        let added = asked
            .iter()
            .map(|u| normalize(u))
            .collect::<Result<BTreeSet<_>, _>>()
            .map_err(anyhow::Error::msg)?;
        let h = self.any_handle(&hash)?;
        let current: BTreeSet<String> = h.shared().trackers.iter().map(|u| u.to_string()).collect();
        let personal = store()
            .lock()
            .map(|s| s.get(&hash).cloned().unwrap_or_default())
            .unwrap_or_default();
        let mut mine = personal.clone();
        mine.extend(
            added
                .iter()
                .filter(|u| !current.contains(*u) || personal.contains(*u))
                .cloned(),
        );
        anyhow::ensure!(
            mine.len() <= MAX_PER_TORRENT,
            "{MAX_PER_TORRENT} trackers ajoutés au plus par torrent."
        );
        let mut wanted = current.clone();
        wanted.extend(added);
        if wanted != current {
            self.reload(&h, &hash, &wanted)?;
        }
        if let Ok(mut s) = store().lock() {
            s.insert(hash.clone(), mine);
            save(&s);
        }
        self.trackers(&hash)
    }

    /// Retire un tracker ajouté à la main (ceux du torrent restent).
    pub fn remove_tracker(&self, hash: &str, url: &str) -> anyhow::Result<Vec<TrackerState>> {
        let hash = hash.to_lowercase();
        let url = normalize(url).map_err(anyhow::Error::msg)?;
        let mut personal = store()
            .lock()
            .map(|s| s.get(&hash).cloned().unwrap_or_default())
            .unwrap_or_default();
        anyhow::ensure!(
            personal.remove(&url),
            "Seuls les trackers que vous avez ajoutés peuvent être retirés."
        );
        let h = self.any_handle(&hash)?;
        let current: BTreeSet<String> = h.shared().trackers.iter().map(|u| u.to_string()).collect();
        let mut wanted = current.clone();
        wanted.remove(&url);
        if wanted != current {
            self.reload(&h, &hash, &wanted)?;
        }
        if let Ok(mut s) = store().lock() {
            if personal.is_empty() {
                s.remove(&hash);
            } else {
                s.insert(hash.clone(), personal);
            }
            save(&s);
        }
        self.trackers(&hash)
    }

    /// Demande à chaque tracker son état pour ce torrent (bouton « Vérifier »).
    pub fn check_trackers(&self, hash: &str) -> anyhow::Result<Vec<TrackerState>> {
        let mut list = self.trackers(hash)?;
        let id = parse_hash(hash)?.0;
        let now = crate::import::text::now();
        let results = self.rt.block_on(futures::future::join_all(
            list.iter().map(|t| scrape::scrape(&t.url, &id)),
        ));
        for (t, result) in list.iter_mut().zip(results) {
            t.checked_at = Some(now);
            match result {
                Ok((seeders, leechers)) => {
                    t.seeders = Some(seeders);
                    t.leechers = Some(leechers);
                }
                Err(e) => t.error = Some(e),
            }
        }
        Ok(list)
    }

    /// Retire puis remet le torrent avec ces trackers.
    fn reload(
        &self,
        h: &Arc<ManagedTorrent>,
        hash: &str,
        trackers: &BTreeSet<String>,
    ) -> anyhow::Result<()> {
        let raw = h
            .metadata
            .load()
            .as_ref()
            .map(|m| m.torrent_bytes.clone())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "Les informations du torrent ne sont pas encore arrivées : réessayez dans un moment."
                )
            })?;
        let list: Vec<String> = trackers.iter().cloned().collect();
        let (_, bytes) =
            super::export::public_torrent(&raw, hash, &list).map_err(|(code, e)| match code {
                "prive" => anyhow::anyhow!(
                    "Ce torrent est marqué « privé » : Veldra Mesh ne lui ajoute pas de tracker."
                ),
                _ => anyhow::anyhow!("Torrent illisible : {e}"),
            })?;
        let (folder, only_files, paused) = (
            h.output_folder().to_string_lossy().into_owned(),
            h.only_files(),
            h.is_paused(),
        );
        let opts = || AddTorrentOptions {
            output_folder: Some(folder.clone()),
            only_files: only_files.clone(),
            paused,
            overwrite: true,
            ..Default::default()
        };
        let id = TorrentIdOrHash::Hash(h.shared().info_hash);
        self.rt.block_on(async {
            self.session.delete(id, false).await?;
            match self
                .session
                .add_torrent(AddTorrent::from_bytes(bytes), Some(opts()))
                .await
            {
                Ok(_) => Ok(()),
                // Échec : on remet le torrent tel qu'il était.
                Err(e) => {
                    let _ = self
                        .session
                        .add_torrent(AddTorrent::from_bytes(raw), Some(opts()))
                        .await;
                    Err(e)
                }
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adresses_acceptees() {
        assert_eq!(
            normalize(" udp://tracker.opentrackr.org:1337/announce ").as_deref(),
            Ok("udp://tracker.opentrackr.org:1337/announce")
        );
        assert!(normalize("https://t.example/abc/announce?pk=x").is_ok());
        assert!(normalize("udp://sans-port.example/announce").is_err());
        assert!(normalize("javascript:alert(1)").is_err());
        assert!(normalize("ftp://t.example/announce").is_err());
        assert!(normalize("http://a b/announce").is_err());
        assert!(normalize(&format!("http://t.example/{}", "a".repeat(MAX_URL))).is_err());
    }

    #[test]
    fn decoupe_le_texte_colle() {
        assert_eq!(
            split("udp://a:1/announce\n\nhttp://b/announce, https://c/announce "),
            vec![
                "udp://a:1/announce",
                "http://b/announce",
                "https://c/announce"
            ]
        );
    }
}
