//! Trackers added by hand by the user to a torrent already being
//! shared or downloaded (issue #62).
//!
//! - Always a user action, torrent by torrent: the software
//!   never adds a tracker on its own.
//! - The added trackers stay on this PC: neither the published `.torrent`, nor the
//!   listing, nor the fingerprint change, and they are never sent to the
//!   other Veldra instances (an announce address may contain a personal
//!   key). The list is kept in `trackers-perso.json`, readable
//!   by the user only.
//! - The engine cannot change the trackers of a running torrent: the
//!   torrent is removed then put back immediately, with the same "info" part,
//!   the same folder, the same selected files and the same pause state.
//!   The fast resume avoids rereading everything.
//! - Private torrents remain refused (#6).

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent};
use veldra_core::paths;

use super::scrape::{self, TrackerState};
use super::{parse_hash, Engine};

/// Trackers added at most per torrent.
const MAX_PER_TORRENT: usize = 30;
/// Maximum length of an announce address.
const MAX_URL: usize = 1024;
const FILE: &str = "trackers-perso.json";

/// Added trackers, by fingerprint (lowercase).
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
            eprintln!("added trackers: cannot save ({e})");
        }
    }
}

/// Accepted announce address (http, https or udp), written as the engine
/// will write it. A readable error otherwise.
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

/// Splits a pasted text (one address per line, or separated by
/// spaces or commas).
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

    /// Trackers of the torrent, the ones added by hand marked `personal`.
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
        // The torrent's own first, then the added ones; in alphabetical order.
        list.sort_by(|a, b| a.personal.cmp(&b.personal).then(a.url.cmp(&b.url)));
        Ok(list)
    }

    /// Adds trackers (pasted text: one address per line).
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

    /// Removes a tracker added by hand (the torrent's own stay).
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

    /// Asks each tracker for its state for this torrent ("Check" button).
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

    /// Removes then puts the torrent back with these trackers.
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
                // Failure: we put the torrent back as it was.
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
    fn addresses_accepted() {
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
    fn splits_the_pasted_text() {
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
