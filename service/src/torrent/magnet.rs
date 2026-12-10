//! Adding a magnet link without blocking the UI.

use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet};
use veldra_core::settings::Settings;

use super::{parse_hash, Engine, Pending};

/// A .torrent announced by `xs` does not exceed this size.
const MAX_XS_BYTES: usize = 4 * 1024 * 1024;

impl Engine {
    /// Adds a magnet link without waiting for its metadata, which can
    /// take several minutes to arrive from peers.
    pub fn add_magnet(&self, magnet: &str, settings: &Settings) -> anyhow::Result<String> {
        let parsed = Magnet::parse(magnet)
            .map_err(|_| anyhow::anyhow!("Ce n'est pas un lien magnet valide."))?;
        let hash = parsed
            .as_id20()
            .ok_or_else(|| {
                anyhow::anyhow!("Seuls les liens magnet BitTorrent v1 sont pris en charge.")
            })?
            .as_string();
        if self
            .session
            .get(TorrentIdOrHash::Hash(parse_hash(&hash)?))
            .is_some()
        {
            return Ok(hash);
        }
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.get(&hash).is_some_and(|p| p.error.is_none()) {
                return Ok(hash);
            }
            let name = parsed
                .name
                .clone()
                .unwrap_or_else(|| "Récupération des informations…".into());
            pending.insert(
                hash.clone(),
                Pending {
                    name,
                    error: None,
                    since: Instant::now(),
                    relaunch: Some(super::mutual_aid::Relaunch {
                        output_folder: Some(settings.download_dir.to_string_lossy().into_owned()),
                        only_files: None,
                    }),
                },
            );
        }
        let opts = AddTorrentOptions {
            output_folder: Some(settings.download_dir.to_string_lossy().into_owned()),
            // Files from an earlier attempt already on disk: verified and resumed.
            overwrite: true,
            ..Default::default()
        };
        let session = self.session.clone();
        let pending = self.pending.clone();
        let local = super::local::torrent_bytes(&hash);
        let magnet = without_local_trackers(magnet);
        let key = hash.clone();
        self.rt.spawn(async move {
            // The .torrent from one of the user's folders, or the one supplied by
            // the source (`xs` parameter), gives the metadata right
            // away, without waiting for peers.
            let add = match local {
                Some(bytes) => AddTorrent::from_bytes(bytes),
                None => source_or_magnet(&magnet, &key).await,
            };
            let result = session.add_torrent(add, Some(opts)).await;
            let cancelled = {
                let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                match &result {
                    Ok(_) => pending.remove(&key).is_none(),
                    Err(e) => {
                        if let Some(p) = pending.get_mut(&key) {
                            p.error = Some(format!("{e:#}"));
                        }
                        false
                    }
                }
            };
            // Cancelled during the search: remove what has just arrived.
            if cancelled {
                if let Ok(h) = parse_hash(&key) {
                    let _ = session.delete(TorrentIdOrHash::Hash(h), false).await;
                }
            }
        });
        Ok(hash)
    }
}

/// The .torrent given in `xs` if it is safe and matches the link, otherwise the
/// magnet link alone (metadata from peers).
pub(super) async fn source_or_magnet(magnet: &str, hash: &str) -> AddTorrent<'static> {
    if let Some(url) = torrent_url(magnet) {
        match fetch_torrent(&url, hash).await {
            Ok(bytes) => return AddTorrent::from_bytes(bytes),
            Err(e) => eprintln!(
                "torrent: source .torrent discarded ({e:#}), metadata from peers"
            ),
        }
    }
    AddTorrent::from_url(magnet.to_owned())
}

/// Downloads the .torrent from an `xs` address. It comes from a listing, hence
/// from anyone: client for public addresses only (DNS and
/// redirects checked, VPN respected), bounded size, and the file must
/// be the one of the magnet link (same hash), otherwise we would download something other
/// than what the listing shows.
async fn fetch_torrent(url: &str, hash: &str) -> anyhow::Result<Vec<u8>> {
    let parsed = reqwest::Url::parse(url)?;
    anyhow::ensure!(
        crate::safe_http::url_allowed(&parsed),
        "adresse locale refusée"
    );
    let client = crate::safe_http::client(Duration::from_secs(30))?;
    let mut resp = client.get(parsed).send().await?.error_for_status()?;
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        out.extend_from_slice(&chunk);
        anyhow::ensure!(out.len() <= MAX_XS_BYTES, "fichier .torrent trop gros");
    }
    check_matches(&out, hash)?;
    Ok(out)
}

/// The .torrent is indeed the one for the hash `hash`.
fn check_matches(torrent: &[u8], hash: &str) -> anyhow::Result<()> {
    let meta = librqbit::torrent_from_bytes(torrent)?;
    anyhow::ensure!(
        meta.info_hash.as_string().eq_ignore_ascii_case(hash),
        "le .torrent ne correspond pas au lien magnet"
    );
    Ok(())
}

/// Removes the trackers (`tr=`) that target this PC or the local network: a magnet
/// link comes from a listing, hence from anyone, and its announcements must not
/// be used to reach the router or the home's devices.
pub(super) fn without_local_trackers(magnet: &str) -> String {
    let Some((head, query)) = magnet.split_once('?') else {
        return magnet.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| match p.strip_prefix("tr=") {
            Some(tr) => public_tracker(&crate::import::text::decode(tr)),
            None => true,
        })
        .collect();
    format!("{head}?{}", kept.join("&"))
}

fn public_tracker(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Ipv4(ip)) => veldra_core::network::is_public_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => veldra_core::network::is_public_ip(ip.into()),
        // `udp://` is not a scheme known to `url`: the host stays
        // text, even when it is an IP address.
        Some(url::Host::Domain(d)) => match d.trim_matches(['[', ']']).parse() {
            Ok(ip) => veldra_core::network::is_public_ip(ip),
            Err(_) => {
                let d = d.to_ascii_lowercase();
                d != "localhost" && !d.ends_with(".localhost") && !d.ends_with(".local")
            }
        },
        None => false,
    }
}

/// http(s) address of the .torrent file given in `xs` in a magnet link.
pub(super) fn torrent_url(magnet: &str) -> Option<String> {
    let query = magnet.split_once('?')?.1;
    query
        .split('&')
        .filter_map(|p| p.strip_prefix("xs="))
        .map(crate::import::text::decode)
        .find(|u| u.starts_with("https://") || u.starts_with("http://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_torrent_file_address() {
        let m = "magnet:?xt=urn:btih:ab&dn=X&xs=https%3A%2F%2Farchive.org%2Fdownload%2Fx%2Fx_archive.torrent";
        assert_eq!(
            torrent_url(m).as_deref(),
            Some("https://archive.org/download/x/x_archive.torrent")
        );
        assert_eq!(torrent_url("magnet:?xt=urn:btih:ab&xs=urn:x"), None);
    }

    #[test]
    fn torrent_of_another_fingerprint_is_refused() {
        let torrent =
            b"d4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        let hash = librqbit::torrent_from_bytes(&torrent[..])
            .unwrap()
            .info_hash
            .as_string();
        assert!(check_matches(torrent, &hash).is_ok());
        assert!(check_matches(torrent, &hash.to_uppercase()).is_ok());
        assert!(check_matches(torrent, &"0".repeat(40)).is_err());
        assert!(check_matches(b"pas un torrent", &hash).is_err());
    }

    #[test]
    fn local_address_is_not_downloaded() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for url in [
            "http://127.0.0.1:47811/v1/status",
            "http://192.168.1.1/x.torrent",
            "http://localhost/x.torrent",
        ] {
            let err = rt
                .block_on(fetch_torrent(url, &"0".repeat(40)))
                .unwrap_err();
            assert!(err.to_string().contains("locale"), "{url} : {err}");
        }
    }

    #[test]
    fn local_network_trackers_are_removed() {
        let m = "magnet:?xt=urn:btih:ab&tr=udp%3A%2F%2F192.168.1.1%3A80&dn=X\
                 &tr=udp%3A%2F%2Ftracker.example.org%3A1337&tr=http%3A%2F%2Flocalhost%2Fa\
                 &tr=http%3A%2F%2F127.0.0.1%3A47811%2Fv1";
        assert_eq!(
            without_local_trackers(m),
            "magnet:?xt=urn:btih:ab&dn=X&tr=udp%3A%2F%2Ftracker.example.org%3A1337"
        );
    }
}
