//! Fiche d'un téléchargement pour l'interface : progression, débits,
//! pairs vus et connectés, disponibilité et problème éventuel.

use std::time::Instant;

use librqbit::{ManagedTorrent, TorrentStatsState};
use serde::Serialize;

use super::diagnose::{self, Facts};
use super::watch::Watch;

#[derive(Debug, Serialize)]
pub struct TorrentInfo {
    /// Empreinte (info hash) en hexadécimal : identifiant stable.
    pub id: String,
    pub name: String,
    /// « metadonnees », « demarrage », « actif », « pause », « file »,
    /// « disque », « termine » ou « erreur ».
    pub state: &'static str,
    pub progress: f64,
    /// Octets reçus *et vérifiés* (empreinte de chaque morceau contrôlée).
    pub downloaded_bytes: u64,
    pub uploaded_bytes: u64,
    pub total_bytes: u64,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub eta_secs: Option<u64>,
    /// Message brut du moteur, pour le détail.
    pub error: Option<String>,
    pub folder: String,
    /// Pairs connectés qui envoient ou reçoivent ce fichier.
    pub peers: u32,
    /// Pairs annoncés (DHT, trackers, autres pairs), joignables ou non.
    pub peers_seen: u32,
    /// Pairs connectés qui ont le fichier complet.
    pub seeders: u32,
    /// « complet », « web », « verifie », « connectes », « vus » ou « aucun ».
    pub availability: &'static str,
    /// Code du problème à expliquer (voir `diagnose`), traduit par l'interface.
    pub problem: Option<&'static str>,
    /// Place qui manque sur le disque, si le téléchargement l'attend.
    pub missing_bytes: Option<u64>,
    /// Plus gros fichier : bouton « Lire » ou « Ouvrir » de la ligne.
    pub main_file: Option<super::files::MainFile>,
    /// Exécutables repérés dans le torrent (voir `executables`).
    pub executables: Option<super::executables::Alert>,
    /// Site d'où les morceaux arrivent en ce moment (sources web).
    pub web_host: Option<String>,
    /// Durée de partage choisie (voir `duree`). Absente : sans fin.
    pub seed: Option<super::duration::SeedInfo>,
    /// Demande aux Veldra connectés quand personne n'est trouvé (voir
    /// `partageurs`). Absente : pas encore demandé.
    #[serde(rename = "entraide")]
    pub mutual_aid: Option<crate::sharers::State>,
}

const MIB: f64 = 1024.0 * 1024.0;

pub fn of(h: &ManagedTorrent, watch: &Watch, listening: bool, now: Instant) -> TorrentInfo {
    let s = h.stats();
    let id = h.info_hash().as_string();
    let hold = watch.holds.get(&id).copied();
    let state = match s.state {
        _ if s.finished => "termine",
        _ if hold.is_some() => hold.map_or("pause", |h| h.state()),
        _ if s.error.is_some() => "erreur",
        TorrentStatsState::Initializing { .. } => "demarrage",
        TorrentStatsState::Live => "actif",
        TorrentStatsState::Paused => "pause",
        TorrentStatsState::Error => "erreur",
    };
    let live = s.live.as_ref();
    let speed = |mbps: f64| (mbps * MIB) as u64;
    let down = live.map(|l| speed(l.download_speed.mbps)).unwrap_or(0);
    let remaining = s.total_bytes.saturating_sub(s.progress_bytes);
    let peers = live.map(|l| &l.snapshot.peer_stats);
    let track = watch.tracks.get(&id);
    let facts = Facts {
        error: s.error.as_deref(),
        hold,
        pending_for: None,
        live_for: track.map(|t| now.duration_since(t.since)),
        seen: peers.map_or(0, |p| p.seen),
        connected: peers.map_or(0, |p| p.live),
        unverified_for: track.map(|t| now.duration_since(t.verified_at.unwrap_or(t.since))),
        received_for: track.and_then(|t| t.verified_at.map(|v| now.duration_since(v))),
        private: h.with_metadata(|m| m.info.info().private).unwrap_or(false),
        finished: s.finished,
        listening,
        web_stale: watch.web_stale.get(&id).copied().unwrap_or(0),
    };
    let web = watch.web.get(&id);
    let mut info = TorrentInfo {
        name: h
            .name()
            .unwrap_or_else(|| "Récupération des informations…".into()),
        state,
        progress: if s.total_bytes > 0 {
            s.progress_bytes as f64 / s.total_bytes as f64
        } else {
            0.0
        },
        downloaded_bytes: s.progress_bytes,
        uploaded_bytes: s.uploaded_bytes,
        total_bytes: s.total_bytes,
        download_bps: down,
        upload_bps: live.map(|l| speed(l.upload_speed.mbps)).unwrap_or(0),
        eta_secs: (down > 0 && remaining > 0).then(|| remaining / down),
        error: s.error.clone(),
        folder: h.output_folder().to_string_lossy().into_owned(),
        peers: facts.connected,
        peers_seen: facts.seen,
        seeders: peers.map_or(0, |p| p.live_seeders),
        availability: diagnose::availability(&facts),
        problem: diagnose::problem(&facts),
        missing_bytes: watch.missing.get(&id).copied(),
        main_file: super::files::main_file(h, &s.file_progress),
        executables: None,
        web_host: None,
        seed: None,
        mutual_aid: None,
        id,
    };
    // Morceaux reçus des sources web : le moteur, mis de côté, ne les voit
    // pas encore ; on montre l'avancée réelle.
    if let Some(job) = web {
        let done = job.done().min(job.total);
        let speed = job.speed();
        let remaining = job.total - done;
        info.state = "actif";
        info.progress = if job.total > 0 {
            done as f64 / job.total as f64
        } else {
            0.0
        };
        info.downloaded_bytes = done;
        info.total_bytes = info.total_bytes.max(job.total);
        info.download_bps = speed;
        info.eta_secs = (speed > 0 && remaining > 0).then(|| remaining / speed);
        info.availability = "web";
        info.problem = None;
        info.web_host = Some(job.host.clone());
    }
    info
}

/// Lien magnet dont le moteur cherche encore les métadonnées.
pub fn pending(
    id: &str,
    name: &str,
    error: Option<&str>,
    searching_for: std::time::Duration,
) -> TorrentInfo {
    let facts = Facts {
        error,
        pending_for: Some(searching_for),
        ..Facts::default()
    };
    TorrentInfo {
        id: id.to_owned(),
        name: name.to_owned(),
        state: if error.is_some() {
            "erreur"
        } else {
            "metadonnees"
        },
        progress: 0.0,
        downloaded_bytes: 0,
        uploaded_bytes: 0,
        total_bytes: 0,
        download_bps: 0,
        upload_bps: 0,
        eta_secs: None,
        error: error.map(str::to_owned),
        folder: String::new(),
        peers: 0,
        peers_seen: 0,
        seeders: 0,
        availability: diagnose::availability(&facts),
        problem: diagnose::problem(&facts),
        missing_bytes: None,
        main_file: None,
        executables: None,
        web_host: None,
        seed: None,
        mutual_aid: None,
    }
}
