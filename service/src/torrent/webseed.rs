//! Sources web d'un torrent (BEP 19, clé `url-list`) : quand aucun pair
//! n'envoie de données, les morceaux sont demandés en HTTP (requêtes
//! `Range`) aux adresses données par le .torrent, puis vérifiés un par un
//! par leur empreinte SHA-1 avant d'être écrits.
//!
//! C'est le cas des torrents d'Archive.org : leurs fichiers sont servis par
//! les serveurs d'Archive.org, mais presque personne ne les partage en
//! pair à pair. Le moteur (librqbit) ne connaît pas les sources web ; sans
//! ce module, ces téléchargements restaient à 0 %.
//!
//! Déroulé, piloté par le superviseur :
//! 1. un téléchargement qui a des sources web et qui n'avance pas (rien de
//!    vérifié depuis une minute, ou moins de 100 Kio/s) est mis en attente
//!    « web » dans le moteur ;
//! 2. les morceaux manquants sont lus sur le disque (déjà bons : gardés),
//!    sinon demandés aux sources web, vérifiés puis écrits à leur place ;
//! 3. le torrent est rendu au moteur, qui revérifie tous les fichiers :
//!    il passe à « Terminé » et se partage ensuite en pair à pair.
//!
//! Un morceau dont l'empreinte ne correspond chez aucune source n'est jamais
//! écrit (fichier modifié sur le site depuis la création du torrent) : il
//! reste à recevoir des pairs. Les adresses passent par `safe_http` (jamais
//! le réseau local) et rien ne part quand le VPN est coupé.

use std::collections::VecDeque;
use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent};

use crate::bencode::{self, Value};

use super::watch::Hold;
use super::{parse_hash, Engine};

/// Sans données vérifiées depuis ce délai, on passe aux sources web.
pub const WEB_AFTER: Duration = Duration::from_secs(60);
/// Débit moyen (vérifié) en dessous duquel les pairs sont jugés trop lents.
pub const WEB_SLOW_BPS: u64 = 100 * 1024;
/// Nouvel essai après des sources injoignables.
const RETRY_UNREACHABLE: Duration = Duration::from_secs(10 * 60);
/// Nouvel essai quand seuls des morceaux modifiés sur le site manquent.
const RETRY_STALE: Duration = Duration::from_secs(6 * 60 * 60);
/// Morceaux demandés en même temps.
const WORKERS: usize = 4;
/// Échecs d'affilée avant d'écarter une source.
const MAX_FAILS: u32 = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Taille de morceau maximale acceptée (BitTorrent n'en utilise pas de plus
/// grosse) : un .torrent piégé ne peut pas faire réserver des gigaoctets.
const MAX_PIECE: u64 = 64 * 1024 * 1024;

/// Fichier du torrent, à sa place dans le flux continu des données.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFile {
    pub offset: u64,
    pub len: u64,
    /// `nom/dossier/fichier`, chaque partie encodée pour une adresse.
    pub url_path: String,
    /// Fichier de remplissage (BEP 47) : des zéros, jamais demandés.
    pub padding: bool,
    /// Chemin sur le disque, relatif au dossier du téléchargement.
    pub disk: PathBuf,
}

/// Ce qu'il faut savoir d'un torrent pour le télécharger en HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub piece_length: u64,
    pub total: u64,
    pub hashes: Vec<[u8; 20]>,
    pub files: Vec<WebFile>,
    /// Torrent à plusieurs fichiers (adresse = source + nom + chemin).
    pub multi: bool,
    /// Adresses http(s) de la clé `url-list`.
    pub seeds: Vec<String>,
}

/// Lit les sources web d'un .torrent. `None` s'il n'en a aucune.
pub fn layout(torrent: &[u8]) -> anyhow::Result<Option<Layout>> {
    let Value::Dict(root) = bencode::decode(torrent)? else {
        anyhow::bail!(".torrent illisible");
    };
    let seeds: Vec<String> = match root.get(b"url-list".as_slice()) {
        Some(Value::Bytes(b)) => vec![b.clone()],
        Some(Value::List(l)) => l
            .iter()
            .filter_map(|v| match v {
                Value::Bytes(b) => Some(b.clone()),
                _ => None,
            })
            .collect(),
        _ => Vec::new(),
    }
    .into_iter()
    .filter_map(|b| String::from_utf8(b).ok())
    .map(|s| s.trim().to_owned())
    .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
    .collect();
    if seeds.is_empty() {
        return Ok(None);
    }
    let Some(Value::Dict(info)) = root.get(b"info".as_slice()) else {
        anyhow::bail!(".torrent sans partie « info »");
    };
    let bytes = |key: &str| match info.get(key.as_bytes()) {
        Some(Value::Bytes(b)) => Some(b.as_slice()),
        _ => None,
    };
    let int = |v: Option<&Value>| match v {
        Some(Value::Int(n)) if *n >= 0 => Some(*n as u64),
        _ => None,
    };
    let name = bytes("name").ok_or_else(|| anyhow::anyhow!(".torrent sans nom"))?;
    let piece_length = int(info.get(b"piece length".as_slice()))
        .filter(|n| *n > 0 && *n <= MAX_PIECE)
        .ok_or_else(|| anyhow::anyhow!("taille des morceaux absente"))?;
    let pieces = bytes("pieces").ok_or_else(|| anyhow::anyhow!("empreintes absentes"))?;
    anyhow::ensure!(pieces.len() % 20 == 0, "empreintes illisibles");
    let hashes: Vec<[u8; 20]> = pieces
        .chunks_exact(20)
        .map(|c| c.try_into().expect("20 octets"))
        .collect();

    let mut files = Vec::new();
    let mut offset = 0u64;
    let multi = match info.get(b"files".as_slice()) {
        Some(Value::List(list)) => {
            for f in list {
                let Value::Dict(f) = f else {
                    anyhow::bail!("liste de fichiers illisible");
                };
                let len = int(f.get(b"length".as_slice()))
                    .ok_or_else(|| anyhow::anyhow!("taille de fichier absente"))?;
                let Some(Value::List(parts)) = f.get(b"path".as_slice()) else {
                    anyhow::bail!("chemin de fichier absent");
                };
                let parts: Vec<&[u8]> = parts
                    .iter()
                    .filter_map(|p| match p {
                        Value::Bytes(b) => Some(b.as_slice()),
                        _ => None,
                    })
                    .collect();
                anyhow::ensure!(!parts.is_empty(), "chemin de fichier vide");
                let padding = matches!(f.get(b"attr".as_slice()),
                    Some(Value::Bytes(a)) if a.contains(&b'p'));
                let url_path = std::iter::once(name)
                    .chain(parts.iter().copied())
                    .map(encode)
                    .collect::<Vec<_>>()
                    .join("/");
                let disk = parts
                    .iter()
                    .map(|p| String::from_utf8_lossy(p).into_owned())
                    .collect();
                files.push(WebFile {
                    offset,
                    len,
                    url_path,
                    padding,
                    disk,
                });
                offset = offset
                    .checked_add(len)
                    .ok_or_else(|| anyhow::anyhow!("taille totale illisible"))?;
            }
            true
        }
        _ => {
            let len = int(info.get(b"length".as_slice()))
                .ok_or_else(|| anyhow::anyhow!("taille absente"))?;
            files.push(WebFile {
                offset: 0,
                len,
                url_path: encode(name),
                padding: false,
                disk: PathBuf::from(String::from_utf8_lossy(name).into_owned()),
            });
            offset = len;
            false
        }
    };
    let expected = offset.div_ceil(piece_length);
    anyhow::ensure!(
        hashes.len() as u64 == expected,
        "nombre de morceaux incohérent"
    );
    Ok(Some(Layout {
        piece_length,
        total: offset,
        hashes,
        files,
        multi,
        seeds,
    }))
}

/// Encodage d'une partie de chemin pour une adresse (RFC 3986).
fn encode(part: &[u8]) -> String {
    let mut out = String::with_capacity(part.len());
    for &b in part {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Morceau d'un fichier couvert par un morceau du torrent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub file: usize,
    pub start: u64,
    pub len: u64,
}

impl Layout {
    /// Adresse d'un fichier chez une source (BEP 19).
    pub fn url(&self, seed: &str, file: &WebFile) -> String {
        if self.multi || seed.ends_with('/') {
            let sep = if seed.ends_with('/') { "" } else { "/" };
            format!("{seed}{sep}{}", file.url_path)
        } else {
            seed.to_owned()
        }
    }

    pub fn piece_len(&self, piece: usize) -> u64 {
        let start = piece as u64 * self.piece_length;
        self.piece_length.min(self.total.saturating_sub(start))
    }

    /// Fichiers couverts par un morceau, dans l'ordre.
    pub fn segments(&self, piece: usize) -> Vec<Segment> {
        let start = piece as u64 * self.piece_length;
        let end = start + self.piece_len(piece);
        self.files
            .iter()
            .enumerate()
            .filter(|(_, f)| f.len > 0 && f.offset < end && f.offset + f.len > start)
            .map(|(i, f)| {
                let s = start.max(f.offset);
                let e = end.min(f.offset + f.len);
                Segment {
                    file: i,
                    start: s - f.offset,
                    len: e - s,
                }
            })
            .collect()
    }

    /// Morceaux à télécharger : tous, ou ceux des fichiers choisis.
    pub fn wanted_pieces(&self, only_files: Option<&[usize]>) -> Vec<usize> {
        (0..self.hashes.len())
            .filter(|&p| match only_files {
                None => true,
                Some(only) => self
                    .segments(p)
                    .iter()
                    .any(|s| only.contains(&s.file) && !self.files[s.file].padding),
            })
            .collect()
    }
}

fn sha1(data: &[u8]) -> [u8; 20] {
    sha1_smol::Sha1::from(data).digest().bytes()
}

/// Morceau déjà présent et correct sur le disque.
pub fn piece_on_disk(layout: &Layout, folder: &Path, piece: usize) -> bool {
    let mut data = Vec::with_capacity(layout.piece_len(piece) as usize);
    for seg in layout.segments(piece) {
        let file = &layout.files[seg.file];
        if file.padding {
            data.resize(data.len() + seg.len as usize, 0);
            continue;
        }
        let Ok(mut f) = std::fs::File::open(folder.join(&file.disk)) else {
            return false;
        };
        let mut buf = vec![0; seg.len as usize];
        if f.seek(SeekFrom::Start(seg.start)).is_err() || f.read_exact(&mut buf).is_err() {
            return false;
        }
        data.extend_from_slice(&buf);
    }
    sha1(&data) == layout.hashes[piece]
}

/// Écrit un morceau vérifié à sa place.
pub fn write_piece(
    layout: &Layout,
    folder: &Path,
    piece: usize,
    data: &[u8],
) -> std::io::Result<()> {
    let mut pos = 0usize;
    for seg in layout.segments(piece) {
        let file = &layout.files[seg.file];
        let part = &data[pos..pos + seg.len as usize];
        pos += seg.len as usize;
        if file.padding {
            continue;
        }
        let path = folder.join(&file.disk);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
        f.seek(SeekFrom::Start(seg.start))?;
        f.write_all(part)?;
    }
    Ok(())
}

/// Résultat de la demande d'un morceau à une source.
enum Fetch {
    Ok(Vec<u8>),
    /// Reçu, mais l'empreinte ne correspond pas.
    Mismatch,
    /// Source injoignable ou réponse inattendue.
    Failed(String),
}

async fn fetch_piece(
    client: &reqwest::Client,
    layout: &Layout,
    seed: &str,
    piece: usize,
    job: &Job,
) -> Fetch {
    let mut data = Vec::with_capacity(layout.piece_len(piece) as usize);
    for seg in layout.segments(piece) {
        let file = &layout.files[seg.file];
        if file.padding {
            data.resize(data.len() + seg.len as usize, 0);
            continue;
        }
        match fetch_range(client, &layout.url(seed, file), seg, file.len, job).await {
            Ok(part) => data.extend_from_slice(&part),
            Err(e) => return Fetch::Failed(e),
        }
    }
    if sha1(&data) == layout.hashes[piece] {
        Fetch::Ok(data)
    } else {
        Fetch::Mismatch
    }
}

async fn fetch_range(
    client: &reqwest::Client,
    url: &str,
    seg: Segment,
    file_len: u64,
    job: &Job,
) -> Result<Vec<u8>, String> {
    let parsed = reqwest::Url::parse(url).map_err(|e| e.to_string())?;
    if !allowed(&parsed) {
        return Err("adresse refusée".into());
    }
    let whole = seg.start == 0 && seg.len == file_len;
    let end = seg.start + seg.len - 1;
    let mut resp = client
        .get(parsed)
        .header(reqwest::header::RANGE, format!("bytes={}-{end}", seg.start))
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    match status {
        206 => {
            // Le serveur doit renvoyer exactement la plage demandée.
            let range = resp
                .headers()
                .get(reqwest::header::CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            if !range.starts_with(&format!("bytes {}-{end}/", seg.start)) {
                return Err(format!("plage inattendue : {range}"));
            }
        }
        200 if whole => {}
        _ => return Err(format!("réponse HTTP {status}")),
    }
    let mut out = Vec::with_capacity(seg.len as usize);
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if job.is_cancelled() {
            return Err("annulé".into());
        }
        out.extend_from_slice(&chunk);
        if out.len() as u64 > seg.len {
            return Err("réponse trop longue".into());
        }
        job.received(chunk.len() as u64).await;
    }
    if out.len() as u64 != seg.len {
        return Err("réponse tronquée".into());
    }
    Ok(out)
}

/// Téléchargement web en cours, suivi par l'interface.
#[derive(Debug)]
pub struct Job {
    /// Octets à obtenir (morceaux voulus).
    pub total: u64,
    /// Octets vérifiés : déjà sur le disque ou reçus et contrôlés.
    done: AtomicU64,
    cancelled: AtomicBool,
    /// Octets reçus, pour le débit (dernières secondes).
    samples: Mutex<VecDeque<(Instant, u64)>>,
    received: AtomicU64,
    /// Débit maximum (octets/s), 0 = libre.
    limit_bps: u64,
    started: Instant,
    /// Hôte de la première source, pour l'affichage.
    pub host: String,
}

impl Job {
    pub fn new(total: u64, host: String, limit_bps: u64) -> Self {
        Self {
            total,
            done: AtomicU64::new(0),
            cancelled: AtomicBool::new(false),
            samples: Mutex::default(),
            received: AtomicU64::new(0),
            limit_bps,
            started: Instant::now(),
            host,
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn done(&self) -> u64 {
        self.done.load(Ordering::Relaxed)
    }

    /// Débit sur les dix dernières secondes, en octets par seconde.
    pub fn speed(&self) -> u64 {
        let now = Instant::now();
        let mut s = self.samples.lock().unwrap_or_else(|e| e.into_inner());
        while s
            .front()
            .is_some_and(|(t, _)| now.duration_since(*t) > Duration::from_secs(10))
        {
            s.pop_front();
        }
        let Some((first, _)) = s.front() else {
            return 0;
        };
        let bytes: u64 = s.iter().map(|(_, n)| n).sum();
        let secs = now.duration_since(*first).as_secs_f64().max(1.0);
        (bytes as f64 / secs) as u64
    }

    async fn received(&self, n: u64) {
        {
            let mut s = self.samples.lock().unwrap_or_else(|e| e.into_inner());
            s.push_back((Instant::now(), n));
        }
        let total = self.received.fetch_add(n, Ordering::Relaxed) + n;
        if self.limit_bps > 0 {
            let due = Duration::from_secs_f64(total as f64 / self.limit_bps as f64);
            let spent = self.started.elapsed();
            if due > spent {
                tokio::time::sleep(due - spent).await;
            }
        }
    }
}

/// Bilan d'un passage par les sources web.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Morceaux reçus et écrits.
    pub written: u32,
    /// Morceaux dont l'empreinte ne correspond chez aucune source.
    pub stale: u32,
    /// Morceaux restés sans réponse (sources injoignables).
    pub failed: u32,
}

impl Outcome {
    pub fn complete(&self) -> bool {
        self.stale == 0 && self.failed == 0
    }
}

/// Complète sur le disque les morceaux voulus, depuis les sources web.
pub async fn run(
    client: reqwest::Client,
    layout: Arc<Layout>,
    folder: PathBuf,
    pieces: Vec<usize>,
    job: Arc<Job>,
) -> Outcome {
    let next = Arc::new(AtomicUsize::new(0));
    let pieces = Arc::new(pieces);
    let fails: Arc<Vec<AtomicU32>> =
        Arc::new(layout.seeds.iter().map(|_| AtomicU32::new(0)).collect());
    let outcome = Arc::new(Mutex::new(Outcome::default()));
    let mut workers = Vec::new();
    for _ in 0..WORKERS {
        let (client, layout, folder, pieces, job, next, fails, outcome) = (
            client.clone(),
            layout.clone(),
            folder.clone(),
            pieces.clone(),
            job.clone(),
            next.clone(),
            fails.clone(),
            outcome.clone(),
        );
        workers.push(tokio::spawn(async move {
            loop {
                if job.is_cancelled() {
                    return;
                }
                let Some(&piece) = pieces.get(next.fetch_add(1, Ordering::Relaxed)) else {
                    return;
                };
                let len = layout.piece_len(piece);
                let (l, f) = (layout.clone(), folder.clone());
                let present = tokio::task::spawn_blocking(move || piece_on_disk(&l, &f, piece))
                    .await
                    .unwrap_or(false);
                if present {
                    job.done.fetch_add(len, Ordering::Relaxed);
                    continue;
                }
                let result = get_piece(&client, &layout, piece, &job, &fails).await;
                let mut o = outcome.lock().unwrap_or_else(|e| e.into_inner());
                match result {
                    Got::Data(data) => {
                        drop(o);
                        let (l, f) = (layout.clone(), folder.clone());
                        let written =
                            tokio::task::spawn_blocking(move || write_piece(&l, &f, piece, &data))
                                .await;
                        let mut o = outcome.lock().unwrap_or_else(|e| e.into_inner());
                        match written {
                            Ok(Ok(())) => {
                                o.written += 1;
                                job.done.fetch_add(len, Ordering::Relaxed);
                            }
                            Ok(Err(e)) => {
                                eprintln!("source web : écriture impossible ({e}), arrêt");
                                o.failed += 1;
                                job.cancel();
                            }
                            Err(_) => o.failed += 1,
                        }
                    }
                    Got::Stale => o.stale += 1,
                    Got::Failed => o.failed += 1,
                }
            }
        }));
    }
    for w in workers {
        let _ = w.await;
    }
    let o = outcome.lock().unwrap_or_else(|e| e.into_inner()).clone();
    o
}

enum Got {
    Data(Vec<u8>),
    Stale,
    Failed,
}

/// Essaie les sources une à une, en commençant par une différente selon le
/// morceau pour répartir la charge. Une source qui échoue plusieurs fois
/// d'affilée est écartée.
async fn get_piece(
    client: &reqwest::Client,
    layout: &Layout,
    piece: usize,
    job: &Job,
    fails: &[AtomicU32],
) -> Got {
    let n = layout.seeds.len();
    let mut mismatches = 0;
    for k in 0..n {
        let i = (piece + k) % n;
        if fails[i].load(Ordering::Relaxed) >= MAX_FAILS {
            continue;
        }
        if job.is_cancelled() {
            return Got::Failed;
        }
        match fetch_piece(client, layout, &layout.seeds[i], piece, job).await {
            Fetch::Ok(data) => {
                fails[i].store(0, Ordering::Relaxed);
                return Got::Data(data);
            }
            Fetch::Mismatch => mismatches += 1,
            Fetch::Failed(e) => {
                if !job.is_cancelled() {
                    eprintln!("source web {} : morceau {piece} : {e}", layout.seeds[i]);
                    fails[i].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    // Une source a bien envoyé le morceau, mais il ne correspond pas : le
    // fichier a changé sur le site depuis la création du torrent.
    if mismatches > 0 {
        Got::Stale
    } else {
        Got::Failed
    }
}

/// Jamais d'adresse du réseau local (les essais, eux, servent en local).
fn allowed(url: &reqwest::Url) -> bool {
    cfg!(test) || crate::safe_http::url_allowed(url)
}

#[cfg(not(test))]
fn http_client() -> reqwest::Result<reqwest::Client> {
    crate::safe_http::client(REQUEST_TIMEOUT)
}

#[cfg(test)]
fn http_client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(REQUEST_TIMEOUT)
        .build()
}

/// Hôte affiché d'une adresse (« archive.org »).
fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_default()
}

impl Engine {
    /// Sources web d'un téléchargement, avec les chemins réels du moteur.
    pub(crate) fn web_layout(h: &ManagedTorrent) -> Option<Layout> {
        let (bytes, disk) = h
            .with_metadata(|m| {
                (
                    m.torrent_bytes.clone(),
                    m.file_infos
                        .iter()
                        .map(|f| f.relative_filename.clone())
                        .collect::<Vec<PathBuf>>(),
                )
            })
            .ok()?;
        let mut layout = layout(&bytes).ok().flatten()?;
        // Le moteur peut avoir corrigé un nom (caractères interdits sous
        // Windows) : on écrit là où il lira.
        if disk.len() == layout.files.len() {
            for (f, d) in layout.files.iter_mut().zip(disk) {
                f.disk = d;
            }
        }
        Some(layout)
    }

    /// Met le téléchargement de côté dans le moteur et le complète depuis
    /// ses sources web.
    pub(crate) fn start_web(&self, h: Arc<ManagedTorrent>, layout: Layout, limit_bps: u64) {
        let hash = h.info_hash().as_string();
        let only = h.only_files();
        let pieces = layout.wanted_pieces(only.as_deref());
        let total = pieces.iter().map(|&p| layout.piece_len(p)).sum();
        let job = Arc::new(Job::new(total, host_of(&layout.seeds[0]), limit_bps));
        {
            let mut w = self.watch();
            w.web.insert(hash.clone(), job.clone());
            w.hold(&hash, Hold::Web);
        }
        self.hold(&h);
        let client = match http_client() {
            Ok(c) => c,
            Err(e) => {
                eprintln!("source web : client HTTP impossible ({e})");
                self.end_web(
                    &hash,
                    &h,
                    &job,
                    Outcome {
                        failed: 1,
                        ..Default::default()
                    },
                );
                return;
            }
        };
        let engine = self.clone();
        let folder = h.output_folder().to_path_buf();
        eprintln!(
            "{hash} : téléchargement depuis {} ({} morceaux)",
            job.host,
            pieces.len()
        );
        self.rt.spawn(async move {
            let outcome = run(client, Arc::new(layout), folder, pieces, job.clone()).await;
            let engine2 = engine.clone();
            let _ = tokio::task::spawn_blocking(move || engine2.end_web(&hash, &h, &job, outcome))
                .await;
        });
    }

    /// Fin d'un passage web : le moteur reprend la main.
    fn end_web(&self, hash: &str, h: &Arc<ManagedTorrent>, job: &Arc<Job>, outcome: Outcome) {
        eprintln!("{hash} : sources web terminées ({outcome:?})");
        {
            let mut w = self.watch();
            // Pause ou retrait voulus pendant ce temps : rien à rendre.
            if job.is_cancelled() && !w.web.get(hash).is_some_and(|j| Arc::ptr_eq(j, job)) {
                return;
            }
            w.web.remove(hash);
            if outcome.stale > 0 {
                w.web_stale.insert(hash.to_owned(), outcome.stale);
            } else {
                w.web_stale.remove(hash);
            }
            if !outcome.complete() {
                let wait = if outcome.failed > 0 {
                    RETRY_UNREACHABLE
                } else {
                    RETRY_STALE
                };
                w.web_retry.insert(hash.to_owned(), Instant::now() + wait);
            }
        }
        let Ok(id) = parse_hash(hash) else { return };
        if self.session.get(TorrentIdOrHash::Hash(id)).is_none() {
            return;
        }
        if outcome.written > 0 {
            // Le moteur ne sait pas que des morceaux sont arrivés : on le
            // lui redonne pour qu'il revérifie les fichiers.
            if let Err(e) = self.readd(h) {
                eprintln!("{hash} : reprise par le moteur impossible ({e:#})");
                if self.session.get(TorrentIdOrHash::Hash(id)).is_some() {
                    self.restart(h);
                }
            }
        } else {
            self.restart(h);
        }
        self.watch().release(hash);
    }

    /// Retire le torrent du moteur (en gardant les fichiers) et le rajoute :
    /// les fichiers sont revérifiés à l'ajout.
    ///
    /// Le rajout peut échouer un moment (état du moteur non écrit sur le
    /// disque…). Le téléchargement ne doit jamais disparaître pour autant :
    /// il reste affiché, le rajout est retenté de plus en plus espacé, et
    /// son .torrent est gardé sur le disque pour un rajout au prochain
    /// démarrage si le service s'arrête entre-temps.
    fn readd(&self, h: &Arc<ManagedTorrent>) -> anyhow::Result<()> {
        let bytes = h.with_metadata(|m| m.torrent_bytes.clone())?;
        let hash = h.info_hash().as_string();
        let folder = h.output_folder().to_path_buf();
        let saved = Saved::new(&self.torrents_dir, &hash);
        saved.write(&bytes, &folder)?;
        let id = TorrentIdOrHash::Hash(h.info_hash());
        self.rt.block_on(self.session.delete(id, false))?;
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.insert(
                hash.clone(),
                super::Pending {
                    name: h.name().unwrap_or_else(|| hash.clone()),
                    error: None,
                    since: Instant::now(),
                    relaunch: None,
                },
            );
        }
        let engine = self.clone();
        let only = h.only_files();
        let task = async move {
            let mut attempt = 0u32;
            loop {
                let opts = AddTorrentOptions {
                    output_folder: Some(folder.to_string_lossy().into_owned()),
                    only_files: only.clone(),
                    overwrite: true,
                    ..Default::default()
                };
                let result = engine
                    .session
                    .add_torrent(AddTorrent::from_bytes(bytes.clone()), Some(opts))
                    .await;
                let done = {
                    let mut pending = engine.pending.lock().unwrap_or_else(|e| e.into_inner());
                    match result {
                        Ok(_) => {
                            pending.remove(&hash);
                            true
                        }
                        // Retiré par l'utilisateur pendant ce temps.
                        Err(_) if !pending.contains_key(&hash) => true,
                        Err(e) => {
                            eprintln!("{hash} : rajout au moteur impossible ({e:#}), nouvel essai");
                            if let Some(p) = pending.get_mut(&hash) {
                                p.error = (attempt >= 2).then(|| format!("{e:#}"));
                            }
                            false
                        }
                    }
                };
                if done {
                    saved.remove();
                    return;
                }
                attempt += 1;
                let wait = READD_WAITS[(attempt as usize - 1).min(READD_WAITS.len() - 1)];
                tokio::time::sleep(wait).await;
            }
        };
        self.rt.spawn(task);
        Ok(())
    }
}

/// Délais entre deux rajouts au moteur.
const READD_WAITS: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// .torrent et dossier d'un téléchargement en cours de rajout au moteur,
/// gardés sur le disque jusqu'à ce que le moteur l'ait repris.
pub(crate) struct Saved {
    torrent: PathBuf,
    folder: PathBuf,
}

impl Saved {
    fn new(torrents_dir: &Path, hash: &str) -> Self {
        Self {
            torrent: torrents_dir.join(format!("{hash}.web.torrent")),
            folder: torrents_dir.join(format!("{hash}.web.dossier")),
        }
    }

    fn write(&self, bytes: &[u8], folder: &Path) -> std::io::Result<()> {
        if let Some(dir) = self.torrent.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&self.folder, folder.to_string_lossy().as_bytes())?;
        std::fs::write(&self.torrent, bytes)
    }

    fn remove(&self) {
        let _ = std::fs::remove_file(&self.torrent);
        let _ = std::fs::remove_file(&self.folder);
    }
}

/// Au démarrage : rajoute les téléchargements qu'un arrêt a laissés hors du
/// moteur pendant leur rajout. Les fichiers sont revérifiés.
pub(crate) fn readd_leftovers(
    session: &Arc<librqbit::Session>,
    rt: &tokio::runtime::Handle,
    torrents_dir: &Path,
) {
    let Ok(entries) = std::fs::read_dir(torrents_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(hash) = name.strip_suffix(".web.torrent") else {
            continue;
        };
        let saved = Saved::new(torrents_dir, hash);
        let (Ok(bytes), Ok(folder)) = (
            std::fs::read(&saved.torrent),
            std::fs::read_to_string(&saved.folder),
        ) else {
            saved.remove();
            continue;
        };
        let present = parse_hash(hash)
            .map(|id| session.get(TorrentIdOrHash::Hash(id)).is_some())
            .unwrap_or(false);
        if !present {
            let opts = AddTorrentOptions {
                output_folder: Some(folder),
                overwrite: true,
                ..Default::default()
            };
            match rt.block_on(session.add_torrent(AddTorrent::from_bytes(bytes), Some(opts))) {
                Ok(_) => eprintln!("{hash} : repris par le moteur après un arrêt"),
                // Gardé : nouvel essai au prochain démarrage.
                Err(e) => {
                    eprintln!("{hash} : reprise impossible ({e:#})");
                    continue;
                }
            }
        }
        saved.remove();
    }
}

#[cfg(test)]
mod tests;
