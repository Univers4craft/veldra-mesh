//! "Generate a .torrent" from a listing: builds a public .torrent file
//! from a magnet link.
//!
//! A magnet only contains the hash: the "info" part of the torrent
//! (names, sizes, piece hashes) is found, in order:
//! 1. in a local .torrent already known ("torrent folder" sources);
//! 2. in the engine, if this torrent is in progress or shared;
//! 3. in a file generated earlier (kept in memory);
//! 4. otherwise from peers (DHT then BEP 9), which can take time:
//!    the request goes out in the background and the UI asks the question again.
//!
//! The produced file keeps the "info" part byte for byte (otherwise
//! the hash would change), keeps only open trackers from the magnet
//! (never a passkey) and refuses a torrent marked private.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrentOptions, AddTorrentResponse, Magnet};
use serde::Serialize;

use super::{parse_hash, Engine};

/// Wait for peers at most: beyond that, nobody is probably sharing
/// this torrent right now.
const PEER_WAIT: Duration = Duration::from_secs(90);
/// Ready files kept in memory (a .torrent rarely weighs more than
/// a few hundred KiB).
const KEEP_READY: usize = 24;
/// An error is forgotten after this delay: a new click retries.
const FORGET_ERROR: Duration = Duration::from_secs(5);

#[derive(Default)]
pub struct Exports {
    jobs: BTreeMap<String, Job>,
}

enum Job {
    Searching,
    Ready {
        name: String,
        bytes: Vec<u8>,
        at: Instant,
    },
    Failed {
        code: &'static str,
        detail: String,
        at: Instant,
    },
}

/// Answer for the UI.
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Export {
    /// Metadata requested from peers.
    #[serde(rename = "recherche")]
    Search,
    /// File ready: `torrent` in standard base64.
    #[serde(rename = "pret")]
    Ready { name: String, torrent: String },
    /// `code` is translated by the UI: "aucun_pair", "prive",
    /// "lien" or "moteur" (then `detail` gives the engine's message).
    #[serde(rename = "erreur")]
    Error { code: &'static str, detail: String },
}

impl Engine {
    /// Gives the .torrent of this magnet if it is already known, otherwise starts its
    /// search among peers and answers "recherche" right away.
    pub fn export_torrent(&self, magnet: &str) -> Export {
        self.export_with(magnet, None)
    }

    /// `peers`: addresses to try right away (attempts).
    fn export_with(&self, magnet: &str, peers: Option<Vec<std::net::SocketAddr>>) -> Export {
        let parsed = match Magnet::parse(magnet) {
            Ok(p) => p,
            Err(_) => return failed("lien", "Ce n'est pas un lien magnet valide."),
        };
        let Some(id) = parsed.as_id20() else {
            return failed(
                "lien",
                "Seuls les liens magnet BitTorrent v1 sont pris en charge.",
            );
        };
        let hash = id.as_string();
        let trackers = open_trackers(magnet);

        {
            let mut exports = self.exports.lock().unwrap_or_else(|e| e.into_inner());
            match exports.jobs.get(&hash) {
                Some(Job::Searching) => return Export::Search,
                Some(Job::Ready { name, bytes, .. }) => return ready(name, bytes),
                Some(Job::Failed { code, detail, at }) if at.elapsed() < FORGET_ERROR => {
                    return failed(code, detail);
                }
                _ => {}
            }
            // Already on disk or in the engine: immediate.
            if let Some(raw) = self.known_metadata(&hash) {
                let job = finish(public_torrent(&raw, &hash, &trackers));
                let answer = answer(&job);
                store(&mut exports, hash, job);
                return answer;
            }
            exports.jobs.insert(hash.clone(), Job::Searching);
        }

        let session = self.session.clone();
        let exports = self.exports.clone();
        let magnet = magnet.to_owned();
        self.rt.spawn(async move {
            // `xs` comes from a listing: public address and same hash
            // required, otherwise the magnet link alone.
            let add = super::magnet::source_or_magnet(&magnet, &hash).await;
            let opts = AddTorrentOptions {
                // Metadata only: nothing is downloaded or added.
                list_only: true,
                initial_peers: peers,
                ..Default::default()
            };
            let job =
                match tokio::time::timeout(PEER_WAIT, session.add_torrent(add, Some(opts))).await {
                    Err(_) => Job::Failed {
                        code: "aucun_pair",
                        detail: String::new(),
                        at: Instant::now(),
                    },
                    Ok(Err(e)) => Job::Failed {
                        code: "moteur",
                        detail: format!("{e:#}"),
                        at: Instant::now(),
                    },
                    Ok(Ok(AddTorrentResponse::ListOnly(r))) => {
                        finish(public_torrent(&r.torrent_bytes, &hash, &trackers))
                    }
                    // Added in the meantime by a download.
                    Ok(Ok(AddTorrentResponse::AlreadyManaged(_, h)))
                    | Ok(Ok(AddTorrentResponse::Added(_, h))) => {
                        match h.with_metadata(|m| info_torrent(&m.info_bytes)) {
                            Ok(raw) => finish(public_torrent(&raw, &hash, &trackers)),
                            Err(e) => Job::Failed {
                                code: "moteur",
                                detail: format!("{e:#}"),
                                at: Instant::now(),
                            },
                        }
                    }
                };
            let mut exports = exports.lock().unwrap_or_else(|e| e.into_inner());
            store(&mut exports, hash, job);
        });
        Export::Search
    }

    /// Complete torrent (or reduced to its "info" part) already known.
    fn known_metadata(&self, hash: &str) -> Option<Vec<u8>> {
        if let Some(bytes) = super::local::torrent_bytes(hash) {
            return Some(bytes);
        }
        let handle = self
            .session
            .get(TorrentIdOrHash::Hash(parse_hash(hash).ok()?))?;
        handle.with_metadata(|m| info_torrent(&m.info_bytes)).ok()
    }
}

fn store(exports: &mut Exports, hash: String, job: Job) {
    exports.jobs.insert(hash, job);
    // The oldest ready files go first.
    while exports
        .jobs
        .values()
        .filter(|j| matches!(j, Job::Ready { .. }))
        .count()
        > KEEP_READY
    {
        let oldest = exports
            .jobs
            .iter()
            .filter_map(|(h, j)| match j {
                Job::Ready { at, .. } => Some((h.clone(), *at)),
                _ => None,
            })
            .min_by_key(|(_, at)| *at)
            .map(|(h, _)| h);
        match oldest {
            Some(h) => exports.jobs.remove(&h),
            None => break,
        };
    }
}

fn finish(result: Result<(String, Vec<u8>), (&'static str, String)>) -> Job {
    match result {
        Ok((name, bytes)) => Job::Ready {
            name,
            bytes,
            at: Instant::now(),
        },
        Err((code, detail)) => Job::Failed {
            code,
            detail,
            at: Instant::now(),
        },
    }
}

fn answer(job: &Job) -> Export {
    match job {
        Job::Searching => Export::Search,
        Job::Ready { name, bytes, .. } => ready(name, bytes),
        Job::Failed { code, detail, .. } => failed(code, detail),
    }
}

fn ready(name: &str, bytes: &[u8]) -> Export {
    use base64::Engine as _;
    Export::Ready {
        name: name.to_owned(),
        torrent: base64::engine::general_purpose::STANDARD.encode(bytes),
    }
}

fn failed(code: &'static str, detail: &str) -> Export {
    Export::Error {
        code,
        detail: detail.to_owned(),
    }
}

/// `d4:info<info>e`: minimal torrent around an "info" part.
fn info_torrent(info: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(info.len() + 8);
    out.extend_from_slice(b"d4:info");
    out.extend_from_slice(info);
    out.push(b'e');
    out
}

/// Open trackers of the magnet (without a personal key), ten at most.
fn open_trackers(magnet: &str) -> Vec<String> {
    let Some((_, query)) = magnet.split_once('?') else {
        return Vec::new();
    };
    let mut out: Vec<String> = Vec::new();
    for value in query.split('&').filter_map(|p| p.strip_prefix("tr=")) {
        let url = crate::import::text::decode(value);
        if crate::import::is_open_tracker(&url) && !out.contains(&url) {
            out.push(url);
        }
        if out.len() == 10 {
            break;
        }
    }
    out
}

/// Public .torrent file: the original "info" part, byte for
/// byte, with only the given open trackers. Also returns the
/// torrent name.
pub fn public_torrent(
    raw: &[u8],
    hash: &str,
    trackers: &[String],
) -> Result<(String, Vec<u8>), (&'static str, String)> {
    let meta = librqbit::torrent_from_bytes(raw)
        .map_err(|e| ("moteur", format!("métadonnées illisibles : {e:#}")))?;
    if !meta.info_hash.as_string().eq_ignore_ascii_case(hash) {
        return Err(("moteur", "métadonnées d'un autre torrent".into()));
    }
    // Removing the flag would change the hash: it would no longer be the
    // same torrent.
    if meta.info.data.private {
        return Err(("prive", String::new()));
    }
    let name = meta
        .info
        .data
        .name
        .as_ref()
        .map(|n| String::from_utf8_lossy(n.as_ref()).into_owned())
        .unwrap_or_else(|| hash.to_owned());

    // Keys in alphabetical order, as the format requires.
    let mut out = Vec::with_capacity(raw.len() + 256);
    out.push(b'd');
    let bytes = |s: &[u8], out: &mut Vec<u8>| {
        out.extend_from_slice(s.len().to_string().as_bytes());
        out.push(b':');
        out.extend_from_slice(s);
    };
    if let Some(first) = trackers.first() {
        bytes(b"announce", &mut out);
        bytes(first.as_bytes(), &mut out);
        bytes(b"announce-list", &mut out);
        out.push(b'l');
        for t in trackers {
            out.push(b'l');
            bytes(t.as_bytes(), &mut out);
            out.push(b'e');
        }
        out.push(b'e');
    }
    bytes(b"created by", &mut out);
    bytes(b"Veldra Mesh", &mut out);
    bytes(b"info", &mut out);
    out.extend_from_slice(meta.info.raw_bytes.as_ref());
    out.push(b'e');
    Ok((name, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(private: bool) -> (Vec<u8>, String) {
        let info: &[u8] = if private {
            b"d6:lengthi7e4:name5:Album12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaa7:privatei1ee"
        } else {
            b"d6:lengthi7e4:name5:Album12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaae"
        };
        let hash = {
            let mut h = sha1_smol::Sha1::new();
            h.update(info);
            h.digest().to_string()
        };
        let tracker = "https://prive.example/announce?pk=abc";
        let mut full = format!("d8:announce{}:{tracker}4:info", tracker.len()).into_bytes();
        full.extend_from_slice(info);
        full.push(b'e');
        (full, hash)
    }

    #[test]
    fn keeps_fingerprint_and_removes_private_tracker() {
        let (full, hash) = sample(false);
        let trackers = vec!["udp://tracker.opentrackr.org:1337/announce".to_owned()];
        let (name, out) = public_torrent(&full, &hash, &trackers).unwrap();
        assert_eq!(name, "Album");
        let again = librqbit::torrent_from_bytes(&out).unwrap();
        assert_eq!(again.info_hash.as_string(), hash);
        let text = String::from_utf8_lossy(&out);
        assert!(!text.contains("prive.example"));
        assert!(text.contains("opentrackr"));
        // Without a tracker: DHT only.
        let (_, bare) = public_torrent(&full, &hash, &[]).unwrap();
        assert!(!String::from_utf8_lossy(&bare).contains("announce"));
        assert_eq!(
            librqbit::torrent_from_bytes(&bare)
                .unwrap()
                .info_hash
                .as_string(),
            hash
        );
    }

    #[test]
    fn refuses_private_torrent_or_other_fingerprint() {
        let (full, hash) = sample(true);
        assert_eq!(public_torrent(&full, &hash, &[]).unwrap_err().0, "prive");
        let (full, _) = sample(false);
        assert_eq!(
            public_torrent(&full, &"0".repeat(40), &[]).unwrap_err().0,
            "moteur"
        );
    }

    #[test]
    fn keeps_only_open_trackers() {
        let m = format!(
            "magnet:?xt=urn:btih:{}&tr={}&tr={}",
            "a".repeat(40),
            crate::import::text::encode("udp://tracker.opentrackr.org:1337/announce"),
            crate::import::text::encode("https://prive.example/announce?passkey=abc"),
        );
        assert_eq!(
            open_trackers(&m),
            vec!["udp://tracker.opentrackr.org:1337/announce".to_owned()]
        );
    }

    /// End to end: one PC shares, another fetches the metadata
    /// from it (BEP 9) without adding anything to its downloads.
    #[test]
    fn fetches_metadata_from_a_peer() {
        use std::sync::Arc;
        let root = std::env::temp_dir().join(format!("veldra-export-{}", std::process::id()));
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

        let rt = tokio::runtime::Runtime::new().unwrap();
        let other = Engine::start_in(
            rt.handle().clone(),
            &settings("l"),
            Vec::new(),
            root.join("l/t"),
        )
        .unwrap();
        let magnet = format!(
            "magnet:?xt=urn:btih:{hash}&dn=Album&tr={}",
            crate::import::text::encode("https://prive.example/announce?passkey=abc")
        );
        let peers = Some(vec![([127, 0, 0, 1], port).into()]);
        assert_eq!(other.export_with(&magnet, peers.clone()), Export::Search);
        let started = Instant::now();
        let torrent = loop {
            match other.export_with(&magnet, peers.clone()) {
                Export::Search => {
                    assert!(started.elapsed() < Duration::from_secs(30), "too long");
                    std::thread::sleep(Duration::from_millis(200));
                }
                Export::Ready { name, torrent } => {
                    assert_eq!(name, "Album");
                    break torrent;
                }
                e => panic!("{e:?}"),
            }
        };
        use base64::Engine as _;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(torrent)
            .unwrap();
        let meta = librqbit::torrent_from_bytes(&bytes).unwrap();
        assert_eq!(meta.info_hash.as_string(), hash);
        assert!(!String::from_utf8_lossy(&bytes).contains("prive.example"));
        // Metadata only: nothing was added to the downloads.
        assert!(other.list().is_empty());
        // The PC that shares has it in its engine: immediate answer.
        assert!(matches!(
            seeder.export_torrent(&magnet),
            Export::Ready { .. }
        ));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn info_only() {
        let (full, hash) = sample(false);
        let meta = librqbit::torrent_from_bytes(&full).unwrap();
        let raw = info_torrent(meta.info.raw_bytes.as_ref());
        assert!(public_torrent(&raw, &hash, &[]).is_ok());
    }
}
