//! Web sources of a torrent (BEP 19, `url-list` key): when no peer
//! sends data, the pieces are requested over HTTP (`Range`
//! requests) from the addresses given by the .torrent, then verified one by one
//! against their SHA-1 hash before being written.
//!
//! This is the case for Archive.org torrents: their files are served by
//! Archive.org's servers, but almost nobody shares them
//! peer to peer. The engine (librqbit) does not know web sources; without
//! this module, these downloads stayed at 0%.
//!
//! Flow, driven by the supervisor:
//! 1. a download that has web sources and is not progressing (nothing
//!    verified for a minute, or under 100 KiB/s) is put on "web"
//!    hold in the engine;
//! 2. the missing pieces are read from disk (already good: kept),
//!    otherwise requested from the web sources, verified then written in place;
//! 3. the torrent is handed back to the engine, which re-verifies all the files:
//!    it goes to "Finished" and is then shared peer to peer.
//!
//! A piece whose hash matches no source is never
//! written (file modified on the site since the torrent was created): it
//! remains to be received from peers. Addresses go through `safe_http` (never
//! the local network) and nothing goes out when the VPN is cut.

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

/// Without verified data for this long, we switch to the web sources.
pub const WEB_AFTER: Duration = Duration::from_secs(60);
/// Average (verified) speed below which peers are judged too slow.
pub const WEB_SLOW_BPS: u64 = 100 * 1024;
/// Retry after unreachable sources.
const RETRY_UNREACHABLE: Duration = Duration::from_secs(10 * 60);
/// Retry when only pieces modified on the site are missing.
const RETRY_STALE: Duration = Duration::from_secs(6 * 60 * 60);
/// Pieces requested at the same time.
const WORKERS: usize = 4;
/// Consecutive failures before dropping a source.
const MAX_FAILS: u32 = 3;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// Maximum accepted piece size (BitTorrent does not use a bigger one):
/// a booby-trapped .torrent cannot make us reserve gigabytes.
const MAX_PIECE: u64 = 64 * 1024 * 1024;

/// File of the torrent, at its place in the continuous data stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebFile {
    pub offset: u64,
    pub len: u64,
    /// `name/folder/file`, each part encoded for an address.
    pub url_path: String,
    /// Padding file (BEP 47): zeros, never requested.
    pub padding: bool,
    /// Path on disk, relative to the download folder.
    pub disk: PathBuf,
}

/// What must be known about a torrent to download it over HTTP.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub piece_length: u64,
    pub total: u64,
    pub hashes: Vec<[u8; 20]>,
    pub files: Vec<WebFile>,
    /// Multi-file torrent (address = source + name + path).
    pub multi: bool,
    /// http(s) addresses from the `url-list` key.
    pub seeds: Vec<String>,
}

/// Reads the web sources of a .torrent. `None` if it has none.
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
        .map(|c| c.try_into().expect("20 bytes"))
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

/// Encoding of a path part for an address (RFC 3986).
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

/// Piece of a file covered by a torrent piece.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Segment {
    pub file: usize,
    pub start: u64,
    pub len: u64,
}

impl Layout {
    /// Address of a file at a source (BEP 19).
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

    /// Files covered by a piece, in order.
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

    /// Pieces to download: all, or those of the chosen files.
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

/// Piece already present and correct on disk.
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

/// Writes a verified piece in place.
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

/// Result of requesting a piece from a source.
enum Fetch {
    Ok(Vec<u8>),
    /// Received, but the hash does not match.
    Mismatch,
    /// Source unreachable or unexpected answer.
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
            // The server must return exactly the requested range.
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

/// Web download in progress, tracked by the UI.
#[derive(Debug)]
pub struct Job {
    /// Bytes to obtain (wanted pieces).
    pub total: u64,
    /// Verified bytes: already on disk or received and checked.
    done: AtomicU64,
    cancelled: AtomicBool,
    /// Bytes received, for the speed (last seconds).
    samples: Mutex<VecDeque<(Instant, u64)>>,
    received: AtomicU64,
    /// Maximum speed (bytes/s), 0 = unlimited.
    limit_bps: u64,
    started: Instant,
    /// Host of the first source, for display.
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

    /// Speed over the last ten seconds, in bytes per second.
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

/// Outcome of a pass over the web sources.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Pieces received and written.
    pub written: u32,
    /// Pieces whose hash matches no source.
    pub stale: u32,
    /// Pieces left unanswered (unreachable sources).
    pub failed: u32,
}

impl Outcome {
    pub fn complete(&self) -> bool {
        self.stale == 0 && self.failed == 0
    }
}

/// Completes the wanted pieces on disk, from the web sources.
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
                                eprintln!("web source: write failed ({e}), stopping");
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

/// Tries the sources one by one, starting with a different one depending on the
/// piece to spread the load. A source that fails several times
/// in a row is dropped.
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
                    eprintln!("web source {}: piece {piece}: {e}", layout.seeds[i]);
                    fails[i].fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
    // A source did send the piece, but it does not match: the
    // file changed on the site since the torrent was created.
    if mismatches > 0 {
        Got::Stale
    } else {
        Got::Failed
    }
}

/// Never a local network address (the tests, however, serve locally).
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

/// Displayed host of an address ("archive.org").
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
    /// Web sources of a download, with the engine's real paths.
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
        // The engine may have corrected a name (characters forbidden on
        // Windows): we write where it will read.
        if disk.len() == layout.files.len() {
            for (f, d) in layout.files.iter_mut().zip(disk) {
                f.disk = d;
            }
        }
        Some(layout)
    }

    /// Puts the download aside in the engine and completes it from
    /// its web sources.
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
                eprintln!("web source: HTTP client unavailable ({e})");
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
            "{hash}: download from {} ({} pieces)",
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

    /// End of a web pass: the engine takes over again.
    fn end_web(&self, hash: &str, h: &Arc<ManagedTorrent>, job: &Arc<Job>, outcome: Outcome) {
        eprintln!("{hash}: web sources finished ({outcome:?})");
        {
            let mut w = self.watch();
            // Pause or removal requested in the meantime: nothing to hand back.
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
            // The engine does not know that pieces arrived: we hand it
            // back so that it re-verifies the files.
            if let Err(e) = self.readd(h) {
                eprintln!("{hash}: engine resume failed ({e:#})");
                if self.session.get(TorrentIdOrHash::Hash(id)).is_some() {
                    self.restart(h);
                }
            }
        } else {
            self.restart(h);
        }
        self.watch().release(hash);
    }

    /// Removes the torrent from the engine (keeping the files) and re-adds it:
    /// the files are re-verified on add.
    ///
    /// The re-add can fail for a while (engine state not written to
    /// disk...). The download must never disappear because of that:
    /// it stays displayed, the re-add is retried with growing delays,
    /// and its .torrent is kept on disk for a re-add at the next
    /// startup if the service stops in the meantime.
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
                        // Removed by the user in the meantime.
                        Err(_) if !pending.contains_key(&hash) => true,
                        Err(e) => {
                            eprintln!("{hash}: engine re-add failed ({e:#}), retrying");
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

/// Delays between two re-adds to the engine.
const READD_WAITS: [Duration; 5] = [
    Duration::from_millis(500),
    Duration::from_secs(2),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// .torrent and folder of a download being re-added to the engine,
/// kept on disk until the engine has taken it back.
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

/// At startup: re-adds the downloads that a stop left outside the
/// engine during their re-add. Files are re-verified.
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
                Ok(_) => eprintln!("{hash}: resumed by the engine after a stop"),
                // Kept: retry at the next startup.
                Err(e) => {
                    eprintln!("{hash}: resume failed ({e:#})");
                    continue;
                }
            }
        }
        saved.remove();
    }
}

#[cfg(test)]
mod tests;
