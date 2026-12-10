//! Engine side of mutual aid between Veldra instances (see `sharers`): knowing whether
//! this PC is sharing a torrent right now, and plugging into a download
//! the sharers found among the connected Veldra instances.

use std::net::SocketAddr;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet};

use super::{parse_hash, Engine};

/// Settings of an add still searching for its metadata: a
/// second search, with the sharer found, starts from the same ones.
#[derive(Clone, Debug)]
pub struct Relaunch {
    pub output_folder: Option<String>,
    pub only_files: Option<Vec<usize>>,
}

impl Engine {
    /// Torrent port if this PC is sharing this torrent right now: it
    /// is running (not paused), already has verified pieces, is not private,
    /// and the torrent port is open here.
    pub fn sharing_port(&self, hash: &str) -> Option<u16> {
        if !self.listening {
            return None;
        }
        let port = self.session.listen_addr()?.port();
        let h = self
            .session
            .get(TorrentIdOrHash::Hash(parse_hash(hash).ok()?))?;
        if h.with_metadata(|m| m.info.info().private).unwrap_or(true) {
            return None;
        }
        let live = h.live()?;
        (live.get_approx_have_bytes() > 0).then_some(port)
    }

    /// This PC's torrent port, if it is listening.
    pub fn torrent_port(&self) -> Option<u16> {
        self.listening
            .then(|| self.session.listen_addr().map(|a| a.port()))
            .flatten()
    }

    /// Plugs these addresses into the torrent. In progress: added right
    /// away. Still without metadata: a second search starts with these
    /// peers, which provide them; the first then ends as "already present".
    /// Returns the number of addresses handed to the engine.
    pub fn add_peers(&self, hash: &str, addrs: &[SocketAddr]) -> usize {
        let Ok(id) = parse_hash(hash) else {
            return 0;
        };
        if let Some(h) = self.session.get(TorrentIdOrHash::Hash(id)) {
            let Some(live) = h.live() else {
                return 0;
            };
            return addrs
                .iter()
                .filter(|a| live.add_peer(**a).unwrap_or(false))
                .count();
        }
        // Only one second search at a time: given back if it fails.
        let relaunch = {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            match pending.get_mut(hash) {
                Some(p) if p.error.is_none() => p.relaunch.take(),
                _ => None,
            }
        };
        let Some(relaunch) = relaunch else {
            return 0;
        };
        let opts = AddTorrentOptions {
            output_folder: relaunch.output_folder.clone(),
            only_files: relaunch.only_files.clone(),
            overwrite: true,
            initial_peers: Some(addrs.to_vec()),
            ..Default::default()
        };
        let session = self.session.clone();
        let pending = self.pending.clone();
        let key = hash.to_owned();
        let magnet = Magnet::from_id20(id, Vec::new(), None).to_string();
        self.rt.spawn(async move {
            let added = tokio::time::timeout(
                std::time::Duration::from_secs(5 * 60),
                session.add_torrent(AddTorrent::from_url(magnet), Some(opts)),
            )
            .await;
            // The "pending" entry stays: the original search
            // removes it when it returns, otherwise it would think it was cancelled.
            let still_wanted = {
                let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                match pending.get_mut(&key) {
                    Some(p) => {
                        if !matches!(added, Ok(Ok(_))) {
                            p.relaunch = Some(relaunch);
                        }
                        true
                    }
                    None => false,
                }
            };
            // Cancelled in the meantime: we remove what just arrived.
            if let Ok(Ok(librqbit::AddTorrentResponse::Added(_, _))) = added {
                if !still_wanted {
                    let _ = session.delete(TorrentIdOrHash::Hash(id), false).await;
                }
            }
        });
        addrs.len()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;

    fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
        let started = Instant::now();
        while !ok() {
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "trop long : {what}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// End to end: one PC shares; another, which finds nobody,
    /// receives its address and downloads, whether the metadata is already
    /// there (running torrent) or not yet (magnet link being searched).
    #[test]
    fn found_sharer_is_hooked_to_the_download() {
        let root = std::env::temp_dir().join(format!("veldra-entraide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let folder = root.join("src/Album");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("piste.flac"), vec![7u8; 300_000]).unwrap();
        let created =
            crate::maketorrent::create(&folder, &crate::maketorrent::Progress::default()).unwrap();
        let hash = hex::encode(created.info_hash);
        let settings = |dir: &str| {
            let mut s = veldra_core::settings::Settings {
                download_dir: root.join(dir).join("dl"),
                ..Default::default()
            };
            s.network.torrent_port = 0;
            s
        };
        let rt_s = tokio::runtime::Runtime::new().unwrap();
        let seeder = Engine::start_in(
            rt_s.handle().clone(),
            &settings("s"),
            Vec::new(),
            root.join("s/t"),
        )
        .unwrap();
        rt_s.block_on(seeder.seed(&folder, Arc::new(crate::maketorrent::Progress::default())))
            .unwrap();
        let port = seeder.session.listen_addr().unwrap().port();
        wait_for("share ready", || seeder.sharing_port(&hash) == Some(port));
        assert_eq!(seeder.sharing_port(&"b".repeat(40)), None);
        let peer: SocketAddr = ([127, 0, 0, 1], port).into();

        // Magnet link without metadata or peer: a second search starts
        // with the sharer found.
        let rt = tokio::runtime::Runtime::new().unwrap();
        let magnet_side = Engine::start_in(
            rt.handle().clone(),
            &settings("m"),
            Vec::new(),
            root.join("m/t"),
        )
        .unwrap();
        let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Album");
        magnet_side.add_magnet(&magnet, &settings("m")).unwrap();
        assert!(magnet_side.waiting().contains(&hash));
        assert_eq!(magnet_side.add_peers(&hash, &[peer]), 1);
        assert_eq!(
            magnet_side.add_peers(&hash, &[peer]),
            0,
            "only one second search at a time"
        );
        wait_for("download by magnet", || {
            magnet_side
                .list()
                .iter()
                .any(|t| t.id == hash && t.progress >= 1.0)
        });
        assert_eq!(
            std::fs::read(root.join("m/dl/piste.flac")).unwrap().len(),
            300_000
        );

        // Running torrent with nobody: the peer is added right away.
        let live_side = Engine::start_in(
            rt.handle().clone(),
            &settings("l"),
            Vec::new(),
            root.join("l/t"),
        )
        .unwrap();
        let opts = AddTorrentOptions {
            output_folder: Some(root.join("l/dl").to_string_lossy().into_owned()),
            ..Default::default()
        };
        rt.block_on(
            live_side
                .session
                .add_torrent(AddTorrent::from_bytes(created.torrent.clone()), Some(opts)),
        )
        .unwrap();
        wait_for("torrent en cours", || {
            live_side
                .session
                .get(TorrentIdOrHash::Hash(parse_hash(&hash).unwrap()))
                .is_some_and(|h| h.live().is_some())
        });
        // Without the given peer, nothing arrives.
        std::thread::sleep(Duration::from_secs(2));
        assert!(live_side
            .list()
            .iter()
            .all(|t| t.id != hash || t.progress < 1.0));
        assert_eq!(live_side.add_peers(&hash, &[peer]), 1);
        wait_for("download in progress", || {
            live_side
                .list()
                .iter()
                .any(|t| t.id == hash && t.progress >= 1.0)
        });
        let _ = std::fs::remove_dir_all(&root);
    }
}
