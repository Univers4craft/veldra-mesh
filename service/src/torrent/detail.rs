//! Santé détaillée d'un téléchargement, pour le panneau « Santé » :
//! carte des morceaux, pairs par état, progression par fichier et verdict.

use librqbit::api::TorrentIdOrHash;
use serde::Serialize;

use super::files::{self, FileEntry};
use super::Engine;

/// Cases de la carte des morceaux.
const MAP_CELLS: usize = 120;

#[derive(Debug, Default, Serialize)]
pub struct Peers {
    /// Annoncés (DHT, trackers, autres pairs), joignables ou non.
    pub seen: u32,
    /// En attente d'un essai de connexion.
    pub queued: u32,
    pub connecting: u32,
    /// Connectés en ce moment.
    pub live: u32,
    /// Connectés qui ont le fichier complet (sources complètes).
    pub seeders: u32,
    /// Injoignables ou partis.
    pub dead: u32,
    /// Connectés mais sans rien d'utile pour nous.
    pub not_needed: u32,
    pub tcp: u32,
    pub utp: u32,
}

#[derive(Debug, Serialize)]
pub struct Detail {
    pub pieces_total: u32,
    pub pieces_have: u32,
    pub piece_bytes: u32,
    /// Part reçue de chaque case (0 à 100), dans l'ordre du torrent.
    pub map: Vec<u8>,
    pub peers: Peers,
    /// Temps moyen pour recevoir un morceau, en millisecondes.
    pub avg_piece_ms: Option<u64>,
    /// Octets reçus des pairs (vérifiés ou non) depuis le démarrage.
    pub fetched_bytes: u64,
    pub files: Vec<FileEntry>,
    /// « complet », « bon », « moyen », « faible », « aucun », « arrete » ou « erreur ».
    pub verdict: &'static str,
}

impl Engine {
    pub fn detail(&self, id: &str) -> anyhow::Result<Detail> {
        let h = self.handle(id)?;
        let stats = h.stats();
        let live = stats.live.as_ref();
        let p = live.map(|l| &l.snapshot.peer_stats);
        let peers = p
            .map(|p| Peers {
                seen: p.seen,
                queued: p.queued,
                connecting: p.connecting,
                live: p.live,
                seeders: p.live_seeders,
                dead: p.dead,
                not_needed: p.not_needed,
                tcp: p.live_tcp,
                utp: p.live_utp,
            })
            .unwrap_or_default();
        let api = librqbit::Api::new(self.session.clone(), None);
        // Carte indisponible pendant la vérification des fichiers : vide.
        let (map, pieces_have, pieces_total) =
            match api.api_dump_haves(TorrentIdOrHash::Hash(h.info_hash())) {
                Ok((bits, total)) => {
                    let have: Vec<bool> = bits.iter().by_vals().take(total as usize).collect();
                    let count = have.iter().filter(|b| **b).count() as u32;
                    (cells(&have), count, total)
                }
                Err(_) => (Vec::new(), 0, 0),
            };
        let piece_bytes = h
            .with_metadata(|m| m.info.lengths().default_piece_length())
            .unwrap_or(0);
        let verdict = verdict(
            stats.finished,
            stats.error.is_some(),
            live.is_some(),
            &peers,
        );
        Ok(Detail {
            pieces_total,
            pieces_have,
            piece_bytes,
            map,
            avg_piece_ms: live
                .and_then(|l| l.average_piece_download_time)
                .map(|d| d.as_millis() as u64),
            fetched_bytes: live.map_or(0, |l| l.snapshot.fetched_bytes),
            files: files::list(&h, &stats.file_progress),
            peers,
            verdict,
        })
    }
}

/// Regroupe les morceaux en `MAP_CELLS` cases au plus.
fn cells(have: &[bool]) -> Vec<u8> {
    if have.is_empty() {
        return Vec::new();
    }
    let n = MAP_CELLS.min(have.len());
    (0..n)
        .map(|i| {
            let a = i * have.len() / n;
            let b = ((i + 1) * have.len() / n).max(a + 1);
            let got = have[a..b].iter().filter(|x| **x).count();
            (got * 100 / (b - a)) as u8
        })
        .collect()
}

fn verdict(finished: bool, error: bool, live: bool, p: &Peers) -> &'static str {
    if finished {
        "complet"
    } else if error {
        "erreur"
    } else if !live {
        "arrete"
    } else if p.seeders > 0 {
        "bon"
    } else if p.live > 0 {
        "moyen"
    } else if p.seen > 0 {
        "faible"
    } else {
        "aucun"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piece_map() {
        assert!(cells(&[]).is_empty());
        assert_eq!(cells(&[true, false]), vec![100, 0]);
        let many: Vec<bool> = (0..240).map(|i| i < 120).collect();
        let map = cells(&many);
        assert_eq!(map.len(), MAP_CELLS);
        assert_eq!(map[0], 100);
        assert_eq!(map[MAP_CELLS - 1], 0);
    }

    #[test]
    fn verdicts() {
        let mut p = Peers::default();
        assert_eq!(verdict(true, false, true, &p), "complet");
        assert_eq!(verdict(false, false, true, &p), "aucun");
        p.seen = 3;
        assert_eq!(verdict(false, false, true, &p), "faible");
        p.live = 1;
        assert_eq!(verdict(false, false, true, &p), "moyen");
        p.seeders = 1;
        assert_eq!(verdict(false, false, true, &p), "bon");
        assert_eq!(verdict(false, false, false, &p), "arrete");
    }
}
