//! Recovery after a hard stop (power cut, crash, PC forcibly turned off).
//!
//! The engine keeps the list of torrents in `session.json`, plus a file
//! `<fingerprint>.torrent` and the state of the received pieces (`<fingerprint>.bitv`)
//! per download. It already knows how to redo a full check when
//! a `.bitv` is wrong or truncated, but an unreadable `session.json`
//! prevents it from starting at all: the service would no longer launch.
//!
//! Before startup, we therefore set aside an unreadable `session.json` and the
//! leftovers of interrupted writes; afterwards, we rebuild the list from
//! the `.torrent` files (the engine fully rechecks the partial files already
//! on disk and only redownloads what is missing or damaged), or we
//! tidy up the leftovers of removed downloads.
//!
//! A `session.json` download whose `.torrent` has disappeared (or is
//! empty) is restarted by the engine as a magnet link, and opening
//! the session waits for its metadata forever: veldrad used to hang at
//! "opening the session". These entries are therefore removed from
//! `session.json` before startup and stored in `sans-fichier-torrent.json`
//! (the files already downloaded are not touched). Once the service is
//! running, each one is searched for in the background like a magnet link, without
//! blocking anything; it leaves that file when it is found again or when
//! the user cancels it.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet, Session};
use serde_json::Value;

use super::{parse_hash, Engine, Pending};

const SESSION: &str = "session.json";
/// Downloads removed from `session.json` for lack of a `.torrent`.
const ASIDE: &str = "sans-fichier-torrent.json";

/// Serializes the writes of `sans-fichier-torrent.json`.
static ASIDE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    /// The list of torrents must be rebuilt after startup.
    pub rebuild: bool,
    /// Downloads without a `.torrent`, to be searched for in the background.
    pub aside: Vec<Aside>,
}

/// Download set aside, as `session.json` described it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Aside {
    pub hash: String,
    pub trackers: Vec<String>,
    pub output_folder: Option<String>,
    pub only_files: Option<Vec<usize>>,
    pub paused: bool,
}

impl Aside {
    fn from_entry(hash: &str, entry: &Value) -> Self {
        let mut trackers: Vec<String> = entry["trackers"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|t| t.as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default();
        trackers.sort();
        Self {
            hash: hash.to_owned(),
            trackers,
            output_folder: entry["output_folder"].as_str().map(str::to_owned),
            only_files: entry["only_files"].as_array().map(|a| {
                a.iter()
                    .filter_map(|i| i.as_u64().and_then(|i| usize::try_from(i).ok()))
                    .collect()
            }),
            paused: entry["is_paused"].as_bool().unwrap_or(false),
        }
    }
}

/// To call before opening the engine session.
pub fn prepare(dir: &Path) -> Prepared {
    remove_leftovers(dir);
    let session = dir.join(SESSION);
    let has_torrents = !torrent_files(dir).is_empty();
    match std::fs::read(&session) {
        Ok(raw) if serde_json::from_slice::<Value>(&raw).is_ok() => {
            let db: Value = serde_json::from_slice(&raw).unwrap_or_default();
            Prepared {
                rebuild: false,
                aside: set_aside(dir, db),
            }
        }
        Ok(_) => {
            let aside = dir.join("session.json.illisible");
            eprintln!("torrent list unreadable: rebuilt from the .torrent files");
            if std::fs::rename(&session, &aside).is_err() {
                let _ = std::fs::remove_file(&session);
            }
            Prepared {
                rebuild: true,
                aside: Vec::new(),
            }
        }
        Err(_) => Prepared {
            rebuild: has_torrents,
            aside: load_aside(dir),
        },
    }
}

/// `.torrent` present and non-empty for this fingerprint.
fn has_torrent_file(dir: &Path, hash: &str) -> bool {
    std::fs::metadata(dir.join(format!("{hash}.torrent"))).is_ok_and(|m| m.len() > 0)
}

/// Removes from `session.json` the downloads without a `.torrent` and stores them
/// in `sans-fichier-torrent.json`. Returns all the downloads set
/// aside, including those from previous startups.
fn set_aside(dir: &Path, mut db: Value) -> Vec<Aside> {
    let _guard = ASIDE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut stored = read_aside(dir);
    let mut removed = Vec::new();
    if let Some(torrents) = db.get_mut("torrents").and_then(Value::as_object_mut) {
        torrents.retain(|id, entry| {
            let Some(hash) = entry["info_hash"].as_str().map(str::to_ascii_lowercase) else {
                return true;
            };
            if has_torrent_file(dir, &hash) {
                return true;
            }
            removed.push((id.clone(), hash.clone()));
            stored.insert(hash, entry.clone());
            false
        });
    }
    if !removed.is_empty() {
        // Copy of the original list, just in case.
        let _ = std::fs::copy(
            dir.join(SESSION),
            dir.join("session.json.avant-mise-de-cote"),
        );
        let written = write_atomic(
            &dir.join(ASIDE),
            &Value::Object(stored.iter().map(|(h, e)| (h.clone(), e.clone())).collect()),
        )
        .and_then(|()| write_atomic(&dir.join(SESSION), &db));
        match written {
            Ok(()) => {
                for (id, hash) in &removed {
                    eprintln!(
                        "download {hash} (no. {id}) has no .torrent file: set aside \
                         so as not to block startup, searched for in the background \
                         (the files already received are kept)"
                    );
                }
            }
            Err(e) => {
                eprintln!("could not set aside the downloads without a .torrent: {e:#}")
            }
        }
    }
    stored
        .iter()
        .map(|(hash, entry)| Aside::from_entry(hash, entry))
        .collect()
}

/// Removes from `session.json` the share torrents whose file no longer
/// opens (deleted, renamed, moved or locked by another
/// program). To call before opening the engine session.
///
/// Without this, the engine fails to reload that torrent (the read-only
/// storage does not find the file): the torrent stays in
/// `session.json` without being loaded, and its removal, when the share is
/// redone, does not find it. At the next startup, its fingerprint is no longer
/// that of a share: the engine reloaded it with the normal storage,
/// which recreates the missing files (filled with zeros) in the shared
/// folder, and could even redownload them from peers. A deleted
/// `createNFO.bat` thus reappeared in the share.
///
/// The share is then redone normally, with its new fingerprint.
/// The orphans already left by a previous version in the folder
/// of a share are removed as well (see `share_orphans`). Returns the
/// removed fingerprints.
pub fn forget_unreadable_shares(dir: &Path, shares: &[(String, PathBuf)]) -> Vec<String> {
    let mut dropped: HashSet<String> = shares
        .iter()
        .filter(|(hash, folder)| share_unreadable(dir, hash, folder))
        .map(|(hash, _)| hash.to_ascii_lowercase())
        .collect();
    dropped.extend(share_orphans(dir, shares));
    drop_from_session(dir, dropped)
}

/// Torrents that are already orphans (left by a previous version): absent
/// from the shares, but whose folder is that of a multi-file share
/// or is inside it. These are old versions of that
/// share; the engine reloaded them read-write in the shared
/// folder.
fn share_orphans(dir: &Path, shares: &[(String, PathBuf)]) -> Vec<String> {
    let known: HashSet<String> = shares.iter().map(|(h, _)| h.to_ascii_lowercase()).collect();
    let folders: Vec<PathBuf> = shares
        .iter()
        .filter(|(hash, _)| is_multi_file(dir, hash))
        .map(|(_, folder)| plain(folder))
        .collect();
    if folders.is_empty() {
        return Vec::new();
    }
    let Some(db) = std::fs::read(dir.join(SESSION))
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
    else {
        return Vec::new();
    };
    let Some(torrents) = db.get("torrents").and_then(Value::as_object) else {
        return Vec::new();
    };
    torrents
        .values()
        .filter_map(|entry| {
            let hash = entry["info_hash"].as_str()?.to_ascii_lowercase();
            let out = plain(Path::new(entry["output_folder"].as_str()?));
            (!known.contains(&hash) && folders.iter().any(|f| out.starts_with(f))).then_some(hash)
        })
        .collect()
}

/// Path without the Windows `\\?\` prefix, to compare folders.
fn plain(path: &Path) -> PathBuf {
    let text = path.to_string_lossy();
    PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(&text))
}

/// The torrent `hash` contains several files (its output folder is
/// then the shared folder itself).
fn is_multi_file(dir: &Path, hash: &str) -> bool {
    std::fs::read(dir.join(format!("{}.torrent", hash.to_ascii_lowercase())))
        .ok()
        .and_then(|bytes| {
            librqbit::torrent_from_bytes(&bytes)
                .ok()
                .map(|m| m.info.data.files.is_some())
        })
        .unwrap_or(false)
}

/// Removes `dropped` from `session.json` and deletes their `.torrent` and `.bitv`
/// (never the downloaded or shared files).
fn drop_from_session(dir: &Path, dropped: HashSet<String>) -> Vec<String> {
    if dropped.is_empty() {
        return Vec::new();
    }
    let session = dir.join(SESSION);
    if let Some(mut db) = std::fs::read(&session)
        .ok()
        .and_then(|raw| serde_json::from_slice::<Value>(&raw).ok())
    {
        let mut changed = false;
        if let Some(torrents) = db.get_mut("torrents").and_then(Value::as_object_mut) {
            torrents.retain(|_, entry| {
                let keep = !entry["info_hash"]
                    .as_str()
                    .is_some_and(|h| dropped.contains(&h.to_ascii_lowercase()));
                changed |= !keep;
                keep
            });
        }
        if changed {
            if let Err(e) = write_atomic(&session, &db) {
                eprintln!("unreadable shares not removed from the torrent list: {e:#}");
                return Vec::new();
            }
        }
    }
    let mut out: Vec<String> = dropped.into_iter().collect();
    out.sort();
    for hash in &out {
        for ext in ["torrent", "bitv"] {
            let _ = std::fs::remove_file(dir.join(format!("{hash}.{ext}")));
        }
        eprintln!(
            "share {hash}: a file no longer opens, torrent removed before being redone"
        );
    }
    out
}

/// A file of the torrent `hash` does not open in `folder` (as the
/// read-only storage would open it). `false` if the `.torrent` is missing
/// or unreadable: nothing to check.
fn share_unreadable(dir: &Path, hash: &str, folder: &Path) -> bool {
    let file = dir.join(format!("{}.torrent", hash.to_ascii_lowercase()));
    let Ok(bytes) = std::fs::read(file) else {
        return false;
    };
    let Ok(meta) = librqbit::torrent_from_bytes(&bytes) else {
        return false;
    };
    let Ok(info) = meta.info.data.validate() else {
        return false;
    };
    let missing = info
        .iter_file_details()
        .filter(|f| !f.attrs().padding)
        .any(|f| std::fs::File::open(folder.join(f.filename.to_pathbuf())).is_err());
    missing
}

fn load_aside(dir: &Path) -> Vec<Aside> {
    let _guard = ASIDE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    read_aside(dir)
        .iter()
        .map(|(hash, entry)| Aside::from_entry(hash, entry))
        .collect()
}

fn read_aside(dir: &Path) -> BTreeMap<String, Value> {
    std::fs::read(dir.join(ASIDE))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// The download no longer needs to be searched for (found again or cancelled).
pub(super) fn forget_aside(dir: &Path, hash: &str) {
    let _guard = ASIDE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut stored = read_aside(dir);
    if stored.remove(hash).is_none() {
        return;
    }
    let file = dir.join(ASIDE);
    let result = if stored.is_empty() {
        std::fs::remove_file(&file).map_err(Into::into)
    } else {
        write_atomic(&file, &serde_json::to_value(&stored).unwrap_or_default())
    };
    if let Err(e) = result {
        eprintln!("downloads-set-aside list not updated: {e:#}");
    }
}

fn write_atomic(file: &Path, value: &Value) -> anyhow::Result<()> {
    let tmp = file.with_extension("json.ecriture");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

/// Background search, like a magnet link, of the downloads set
/// aside. They appear in the list as "Récupération des
/// informations…" and can be cancelled like an ordinary magnet.
pub(super) fn search_aside(engine: &Engine, aside: Vec<Aside>) {
    for item in aside {
        let Ok(id) = parse_hash(&item.hash) else {
            continue;
        };
        if engine.session.get(TorrentIdOrHash::Hash(id)).is_some() {
            forget_aside(&engine.torrents_dir, &item.hash);
            continue;
        }
        engine
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                item.hash.clone(),
                Pending {
                    name: "Récupération des informations…".into(),
                    error: None,
                    since: Instant::now(),
                    relaunch: (!item.paused).then(|| super::mutual_aid::Relaunch {
                        output_folder: item.output_folder.clone(),
                        only_files: item.only_files.clone(),
                    }),
                },
            );
        // The .torrent may have come back, or be in a folder of
        // the user: the metadata is then right there.
        let own = std::fs::read(engine.torrents_dir.join(format!("{}.torrent", item.hash)))
            .ok()
            .filter(|b| !b.is_empty());
        let add = match own.or_else(|| super::local::torrent_bytes(&item.hash)) {
            Some(bytes) => AddTorrent::from_bytes(bytes),
            None => AddTorrent::from_url(
                Magnet::from_id20(id, item.trackers.clone(), item.only_files.clone()).to_string(),
            ),
        };
        let opts = AddTorrentOptions {
            paused: item.paused,
            output_folder: item.output_folder.clone(),
            only_files: item.only_files.clone(),
            // The files already received are checked and resumed.
            overwrite: true,
            ..Default::default()
        };
        let session = engine.session.clone();
        let pending = engine.pending.clone();
        let dir = engine.torrents_dir.clone();
        engine.rt.spawn(async move {
            let result = session.add_torrent(add, Some(opts)).await;
            let cancelled = {
                let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                match &result {
                    Ok(_) => pending.remove(&item.hash).is_none(),
                    Err(e) => {
                        if let Some(p) = pending.get_mut(&item.hash) {
                            p.error = Some(format!("{e:#}"));
                        }
                        false
                    }
                }
            };
            if result.is_err() {
                return;
            }
            // Cancelled during the search (the list is already up to date, see
            // `Engine::remove`): we remove what has just arrived.
            if cancelled {
                let _ = session.delete(TorrentIdOrHash::Hash(id), false).await;
            } else {
                forget_aside(&dir, &item.hash);
                eprintln!("download {} found again", item.hash);
            }
        });
    }
}

/// To call once the session is open. `keep`: fingerprints never to
/// touch (My shares, recreated separately). Returns the number of
/// downloads recovered.
pub async fn finish(
    session: &Arc<Session>,
    dir: &Path,
    prepared: &Prepared,
    download_dir: &Path,
    keep: &HashSet<String>,
) -> usize {
    let mut recovered = 0;
    for (hash, file) in torrent_files(dir) {
        if keep.contains(&hash) || known(session, &hash) {
            continue;
        }
        if !prepared.rebuild {
            // Leftover of a download removed during a hard stop.
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::remove_file(dir.join(format!("{hash}.bitv")));
            continue;
        }
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        // The piece state may predate the cut, and the
        // engine only checks it by sampling: full verification.
        let _ = std::fs::remove_file(dir.join(format!("{hash}.bitv")));
        let opts = AddTorrentOptions {
            output_folder: Some(download_dir.to_string_lossy().into_owned()),
            // The partial files already exist: we resume them.
            overwrite: true,
            ..Default::default()
        };
        match session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await
        {
            Ok(_) => recovered += 1,
            Err(e) => eprintln!("download {hash} not recovered: {e:#}"),
        }
    }
    for (hash, file) in bitv_files(dir) {
        if !keep.contains(&hash) && !known(session, &hash) {
            let _ = std::fs::remove_file(file);
        }
    }
    recovered
}

fn known(session: &Session, hash: &str) -> bool {
    hash.parse()
        .is_ok_and(|h| session.get(TorrentIdOrHash::Hash(h)).is_some())
}

/// Temporary files left by an interrupted write.
fn remove_leftovers(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.ends_with(".tmp") || name.contains(".json.tmp.") {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn torrent_files(dir: &Path) -> Vec<(String, PathBuf)> {
    by_extension(dir, "torrent")
}

fn bitv_files(dir: &Path) -> Vec<(String, PathBuf)> {
    by_extension(dir, "bitv")
}

/// Files `<40 hexadecimal characters fingerprint>.<ext>` of the folder.
fn by_extension(dir: &Path, ext: &str) -> Vec<(String, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == ext))
        .filter_map(|p| {
            let stem = p.file_stem()?.to_str()?.to_ascii_lowercase();
            (stem.len() == 40 && stem.bytes().all(|b| b.is_ascii_hexdigit())).then_some((stem, p))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("veldra-recov-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const HASH: &str = "0123456789abcdef0123456789abcdef01234567";

    /// The `createNFO.bat` case: a share file deleted while
    /// Veldra was closed. Its torrent leaves the session before the
    /// engine starts, instead of staying there as an orphan and recreating the
    /// file at the next startup.
    #[test]
    fn share_with_missing_file_leaves_the_session() {
        let dir = scratch("partage-illisible");
        let share = dir.join("Film X (2001)");
        std::fs::create_dir_all(&share).unwrap();
        std::fs::write(share.join("film.mkv"), vec![7u8; 3000]).unwrap();
        std::fs::write(share.join("createNFO.bat"), b"@echo off").unwrap();
        let progress = crate::maketorrent::Progress::default();
        let created = crate::maketorrent::create(&share, &progress).unwrap();
        let hash = librqbit::dht::Id20::new(created.info_hash).as_string();
        let torrents = dir.join("torrents");
        std::fs::create_dir_all(&torrents).unwrap();
        std::fs::write(torrents.join(format!("{hash}.torrent")), &created.torrent).unwrap();
        std::fs::write(torrents.join(format!("{hash}.bitv")), b"\xff").unwrap();
        let entry =
            |h: &str| serde_json::json!({ "info_hash": h, "trackers": [], "output_folder": "x" });
        // Old version of the share left orphaned by a previous
        // Veldra version, in the share's own folder.
        let orphan = "fedcba9876543210fedcba9876543210fedcba98";
        let in_share = format!(r"\\?\{}", share.display());
        let orphan_entry =
            serde_json::json!({ "info_hash": orphan, "trackers": [], "output_folder": in_share });
        let db = serde_json::json!({
            "torrents": { "0": entry(&hash), "1": entry(HASH), "2": orphan_entry }
        });
        std::fs::write(torrents.join(SESSION), db.to_string()).unwrap();
        let shares = vec![(hash.clone(), share.clone())];

        // All the files are there: only the orphan goes.
        assert_eq!(
            forget_unreadable_shares(&torrents, &shares),
            vec![orphan.to_string()]
        );
        assert!(torrents.join(format!("{hash}.torrent")).exists());
        assert!(forget_unreadable_shares(&torrents, &shares).is_empty());

        std::fs::remove_file(share.join("createNFO.bat")).unwrap();
        assert_eq!(
            forget_unreadable_shares(&torrents, &shares),
            vec![hash.clone()]
        );
        let db: Value =
            serde_json::from_slice(&std::fs::read(torrents.join(SESSION)).unwrap()).unwrap();
        let left: Vec<&str> = db["torrents"]
            .as_object()
            .unwrap()
            .values()
            .filter_map(|e| e["info_hash"].as_str())
            .collect();
        // The neighbouring download stays.
        assert_eq!(left, vec![HASH]);
        assert!(!torrents.join(format!("{hash}.torrent")).exists());
        assert!(!torrents.join(format!("{hash}.bitv")).exists());
        // And nothing was recreated in the share.
        assert!(!share.join("createNFO.bat").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unreadable_session_set_aside() {
        let dir = scratch("illisible");
        std::fs::write(dir.join(SESSION), b"{\"torrents\": {\"0\": ").unwrap();
        std::fs::write(dir.join("session.json.tmp"), b"x").unwrap();
        assert!(prepare(&dir).rebuild);
        assert!(!dir.join(SESSION).exists());
        assert!(dir.join("session.json.illisible").exists());
        assert!(!dir.join("session.json.tmp").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn healthy_session_kept() {
        let dir = scratch("saine");
        std::fs::write(dir.join(SESSION), b"{\"torrents\":{}}").unwrap();
        assert!(!prepare(&dir).rebuild);
        assert!(dir.join(SESSION).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_session_with_torrents() {
        let dir = scratch("absente");
        assert!(!prepare(&dir).rebuild);
        std::fs::write(dir.join(format!("{HASH}.torrent")), b"d").unwrap();
        std::fs::write(dir.join("notes.torrent"), b"d").unwrap();
        assert!(prepare(&dir).rebuild);
        assert_eq!(torrent_files(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

    fn entry(hash: &str) -> serde_json::Value {
        serde_json::json!({
            "info_hash": hash,
            "trackers": ["udp://exemple.invalid:1337/announce"],
            "output_folder": "/dl",
            "only_files": [0, 2],
            "is_paused": true,
        })
    }

    #[test]
    fn entry_without_torrent_set_aside() {
        let dir = scratch("sans-torrent");
        std::fs::write(dir.join(format!("{HASH}.torrent")), b"d4:infod").unwrap();
        // Empty .torrent: the engine would also take it for a magnet link.
        std::fs::write(dir.join(format!("{OTHER}.torrent")), b"").unwrap();
        let db = serde_json::json!({"torrents": {"0": entry(HASH), "3": entry(OTHER)}});
        std::fs::write(dir.join(SESSION), serde_json::to_vec(&db).unwrap()).unwrap();

        let prepared = prepare(&dir);
        assert!(!prepared.rebuild);
        assert_eq!(
            prepared.aside,
            vec![Aside {
                hash: OTHER.into(),
                trackers: vec!["udp://exemple.invalid:1337/announce".into()],
                output_folder: Some("/dl".into()),
                only_files: Some(vec![0, 2]),
                paused: true,
            }]
        );
        let kept: serde_json::Value =
            serde_json::from_slice(&std::fs::read(dir.join(SESSION)).unwrap()).unwrap();
        assert_eq!(kept, serde_json::json!({"torrents": {"0": entry(HASH)}}));
        assert!(dir.join("session.json.avant-mise-de-cote").exists());
        assert!(read_aside(&dir).contains_key(OTHER));

        // Next startup: nothing to remove, but still to search for.
        assert_eq!(prepare(&dir).aside.len(), 1);
        forget_aside(&dir, OTHER);
        assert!(!dir.join(ASIDE).exists());
        assert!(prepare(&dir).aside.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn complete_session_intact() {
        let dir = scratch("complete");
        std::fs::write(dir.join(format!("{HASH}.torrent")), b"d4:infod").unwrap();
        let raw = serde_json::to_vec(&serde_json::json!({"torrents": {"0": entry(HASH)}})).unwrap();
        std::fs::write(dir.join(SESSION), &raw).unwrap();
        assert!(prepare(&dir).aside.is_empty());
        assert_eq!(std::fs::read(dir.join(SESSION)).unwrap(), raw);
        assert!(!dir.join(ASIDE).exists());
        assert!(!dir.join("session.json.avant-mise-de-cote").exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
