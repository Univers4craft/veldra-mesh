//! Côté moteur de l'entraide entre Veldra (voir `partageurs`) : savoir si
//! ce PC partage un torrent en ce moment, et brancher sur un téléchargement
//! les partageurs trouvés parmi les Veldra connectés.

use std::net::SocketAddr;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet};

use super::{parse_hash, Engine};

/// Réglages d'un ajout encore à la recherche de ses métadonnées : une
/// seconde recherche, avec le partageur trouvé, part des mêmes.
#[derive(Clone, Debug)]
pub struct Relaunch {
    pub output_folder: Option<String>,
    pub only_files: Option<Vec<usize>>,
}

impl Engine {
    /// Port des torrents si ce PC partage ce torrent en ce moment : il
    /// tourne (pas en pause), a déjà des morceaux vérifiés, n'est pas privé,
    /// et le port des torrents est ouvert ici.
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

    /// Port des torrents de ce PC, s'il écoute.
    pub fn torrent_port(&self) -> Option<u16> {
        self.listening
            .then(|| self.session.listen_addr().map(|a| a.port()))
            .flatten()
    }

    /// Branche ces adresses sur le torrent. En cours : ajoutées tout de
    /// suite. Encore sans métadonnées : une seconde recherche part avec ces
    /// pairs, qui les donnent ; la première finit alors en « déjà présent ».
    /// Rend le nombre d'adresses confiées au moteur.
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
        // Une seule seconde recherche à la fois : rendue si elle échoue.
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
            // L'entrée « en attente » reste : la recherche d'origine la
            // retire à son retour, sans quoi elle croirait à une annulation.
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
            // Annulé pendant ce temps : on retire ce qui vient d'arriver.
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

    /// De bout en bout : un PC partage ; un autre, qui ne trouve personne,
    /// reçoit son adresse et télécharge, que les métadonnées soient déjà
    /// là (torrent en cours) ou pas encore (lien magnet en recherche).
    #[test]
    fn un_partageur_trouve_est_branche_sur_le_telechargement() {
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
        wait_for("partage prêt", || seeder.sharing_port(&hash) == Some(port));
        assert_eq!(seeder.sharing_port(&"b".repeat(40)), None);
        let peer: SocketAddr = ([127, 0, 0, 1], port).into();

        // Lien magnet sans métadonnées ni pair : une seconde recherche part
        // avec le partageur trouvé.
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
            "une seule seconde recherche à la fois"
        );
        wait_for("téléchargement par magnet", || {
            magnet_side
                .list()
                .iter()
                .any(|t| t.id == hash && t.progress >= 1.0)
        });
        assert_eq!(
            std::fs::read(root.join("m/dl/piste.flac")).unwrap().len(),
            300_000
        );

        // Torrent en cours sans personne : le pair est ajouté tout de suite.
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
        // Sans le pair donné, rien n'arrive.
        std::thread::sleep(Duration::from_secs(2));
        assert!(live_side
            .list()
            .iter()
            .all(|t| t.id != hash || t.progress < 1.0));
        assert_eq!(live_side.add_peers(&hash, &[peer]), 1);
        wait_for("téléchargement en cours", || {
            live_side
                .list()
                .iter()
                .any(|t| t.id == hash && t.progress >= 1.0)
        });
        let _ = std::fs::remove_dir_all(&root);
    }
}
