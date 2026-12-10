//! Personal source "folder of .torrent files": the public torrents of a
//! folder of the user, shown in THEIR catalogue only, and
//! only if someone is left to share them (peers found on the
//! DHT). Like any personal source, nothing is passed on to others:
//! a listing only goes to them if the user adds the downloaded
//! folder to My shares.
//!
//! The folder may contain thousands of .torrent files: the DHT is queried
//! in small batches, and each live torrent appears as soon as it is verified.
//! On each re-read, those that nobody has anymore disappear.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use mainline::{Dht, Id};
use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};

use super::text::{clip, encode, now};

/// Simultaneous DHT search batches.
const PARALLEL: usize = 8;
/// Safeguard only: a folder of 66,000 .torrent files must be read in
/// full (the old limit of 20,000 left out all the rest).
const MAX_TORRENTS: usize = 250_000;
const MAX_TORRENT_BYTES: u64 = 10 * 1024 * 1024;
/// Time given to the DHT node to start.
const DHT_WAIT: Duration = Duration::from_secs(120);

pub type SharedDht = Arc<OnceLock<Dht>>;

/// A public .torrent of the folder.
pub struct Found {
    pub hash: String,
    pub path: PathBuf,
    name: String,
    size: u64,
    files: usize,
    contents: super::classify::Contents,
    trackers: Vec<String>,
    release: String,
}

/// Reads the public .torrent files of the folder (private ones are ignored).
pub fn scan(dir: &Path) -> anyhow::Result<Vec<Found>> {
    anyhow::ensure!(dir.is_dir(), "dossier introuvable : {}", dir.display());
    let mut out = Vec::new();
    // Stable order from one read to the next (not the disk's).
    let walker = walkdir::WalkDir::new(dir)
        .max_depth(3)
        .sort_by_file_name()
        .into_iter();
    for entry in walker.filter_map(Result::ok) {
        let p = entry.path();
        let is_torrent = p
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("torrent"));
        if !is_torrent || entry.metadata().map(|m| m.len()).unwrap_or(u64::MAX) > MAX_TORRENT_BYTES
        {
            continue;
        }
        if let Some(found) = read(p) {
            out.push(found);
            if out.len() >= MAX_TORRENTS {
                break;
            }
        }
    }
    Ok(out)
}

fn read(path: &Path) -> Option<Found> {
    let bytes = std::fs::read(path).ok()?;
    let meta = librqbit::torrent_from_bytes(&bytes).ok()?;
    let info = &meta.info.data;
    if info.private {
        return None;
    }
    let name = String::from_utf8_lossy(info.name.as_ref()?.as_ref()).into_owned();
    let mut trackers: Vec<String> = Vec::new();
    let mut add = |t: &[u8]| {
        let t = String::from_utf8_lossy(t).into_owned();
        // No tracker with a personal key in the address.
        let public = (t.starts_with("udp://") || t.starts_with("http"))
            && !t.contains("passkey")
            && !t.contains("/announce/");
        if public && !trackers.contains(&t) && trackers.len() < 5 {
            trackers.push(t);
        }
    };
    if let Some(a) = &meta.announce {
        add(a.as_ref());
    }
    for tier in &meta.announce_list {
        for t in tier {
            add(t.as_ref());
        }
    }
    let mut contents = super::classify::Contents::default();
    match &info.files {
        Some(files) => {
            for f in files {
                let file = f
                    .path
                    .last()
                    .map(|p| String::from_utf8_lossy(p.as_ref()).into_owned());
                contents.add(&file.unwrap_or_default(), f.length);
            }
        }
        None => contents.add(&name, info.length.unwrap_or(0)),
    }
    let release = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    Some(Found {
        hash: meta.info_hash.as_string(),
        path: path.to_owned(),
        size: super::total_length(info),
        files: info.files.as_ref().map_or(1, Vec::len),
        contents,
        name,
        trackers,
        release,
    })
}

/// Number of peers announced on the DHT for this torrent (0: nobody).
// Blocking mainline API, like `node` and `wants` (in a separate thread).
#[allow(deprecated)]
pub async fn peers(dht: &SharedDht, hash: &str) -> anyhow::Result<usize> {
    let dht = wait_for(dht).await?;
    let id = Id::from_bytes(hex::decode(hash)?.as_slice())?;
    let count = tokio::task::spawn_blocking(move || {
        let mut seen = std::collections::HashSet::new();
        for batch in dht.get_peers(id) {
            seen.extend(batch);
        }
        seen.len()
    })
    .await?;
    Ok(count)
}

async fn wait_for(dht: &SharedDht) -> anyhow::Result<Dht> {
    let start = std::time::Instant::now();
    loop {
        if let Some(d) = dht.get() {
            return Ok(d.clone());
        }
        anyhow::ensure!(start.elapsed() < DHT_WAIT, "réseau DHT pas encore prêt");
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

pub fn parallel() -> usize {
    PARALLEL
}

/// Local listing of a live torrent.
pub fn body(
    found: &Found,
    peers: usize,
    // `None`: "Automatic" category, guessed torrent by torrent.
    category: Option<Category>,
    source: &str,
    publisher: &str,
) -> ListingBody {
    let (title, year) = crate::tmdb::guess(&found.name);
    let mut details: BTreeMap<String, String> = crate::mediainfo::from_release(&found.release);
    for (k, v) in crate::mediainfo::from_release(&found.name) {
        details.entry(k).or_insert(v);
    }
    let plural = if found.files > 1 { "s" } else { "" };
    details.insert(
        "fichiers".into(),
        format!("{} fichier{plural}", found.files),
    );
    details.insert("torrent".into(), clip(&found.name, 200));
    let mut magnet = format!(
        "magnet:?xt=urn:btih:{}&dn={}",
        found.hash,
        encode(&found.name)
    );
    for t in &found.trackers {
        magnet.push_str(&format!("&tr={}", encode(t)));
    }
    let plural = if peers > 1 { "s" } else { "" };
    details.insert(
        "pairs".into(),
        format!(
            "{peers} pair{plural} annoncé{plural} sur le DHT le {}",
            today()
        ),
    );
    ListingBody {
        version: FORMAT_VERSION,
        category: category.unwrap_or_else(|| super::classify::guess(&found.name, &found.contents)),
        title: clip(
            if title.is_empty() {
                &found.name
            } else {
                &title
            },
            200,
        ),
        year,
        // Empty: the TMDB summary will be put there (see `enrich`).
        description: String::new(),
        tags: vec!["dossier".into()],
        details,
        external_ids: BTreeMap::from([("dossier".to_owned(), found.hash.clone())]),
        size_bytes: found.size,
        magnet: Some(magnet),
        image_hex: None,
        licence: "Non précisée (source personnelle)".into(),
        publisher: publisher.to_owned(),
        publisher_name: clip(source, 60),
        published_at: now(),
    }
}

/// Today's date (DD/MM/YYYY, UTC).
fn today() -> String {
    date(now())
}

fn date(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    // Conversion days → civil date (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{d:02}/{m:02}/{y}")
}

/// Source key of a listing of this folder (to remove it if it dies).
pub fn source_key(publisher: &str, hash: &str) -> String {
    format!("{publisher}:dossier:{hash}")
}

pub fn dir_of(value: &str) -> PathBuf {
    PathBuf::from(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ignores_private_torrents() {
        let root = std::env::temp_dir().join(format!("veldra-dossier-{}", std::process::id()));
        let data = root.join("Film.2002.MULTi.1080p.BluRay.x265");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("film.mkv"), b"contenu").unwrap();
        let created =
            crate::maketorrent::create(&data, &crate::maketorrent::Progress::default()).unwrap();
        let torrents = root.join("torrents");
        std::fs::create_dir_all(&torrents).unwrap();
        std::fs::write(torrents.join("public.torrent"), &created.torrent).unwrap();
        let mut private = crate::bencode::decode(&created.torrent).unwrap();
        if let crate::bencode::Value::Dict(d) = &mut private {
            if let Some(crate::bencode::Value::Dict(i)) = d.get_mut(b"info".as_slice()) {
                i.insert(b"private".to_vec(), crate::bencode::Value::Int(1));
            }
        }
        std::fs::write(
            torrents.join("prive.torrent"),
            crate::bencode::encode(&private),
        )
        .unwrap();
        let found = scan(&torrents).unwrap();
        assert_eq!(found.len(), 1);
        let b = body(&found[0], 3, Some(Category::Film), "Mes torrents", "ab");
        assert_eq!(b.title, "Film");
        assert_eq!(b.year, Some(2002));
        assert_eq!(b.details["resolution"], "1080p");
        assert!(b.details["pairs"].starts_with("3 pairs"));
        assert!(b.description.is_empty());
        assert_eq!(date(1_796_256_000), "03/12/2026");
        assert_eq!(date(951_782_400), "29/02/2000");
        std::fs::remove_dir_all(root).unwrap();
    }
}
