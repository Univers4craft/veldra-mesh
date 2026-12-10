//! Adding a share by choosing its items: a folder and its filing
//! subfolders ("Films/", "Séries/"…) are quickly analyzed
//! to list the works it contains, with their path and type
//! (guessed as for .torrent folders). The .torrent stored next to
//! a work is checked (same name, same files, same sizes), and
//! each .torrent added by hand finds its work the same way.
//! The verification of the pieces then happens at sharing (`seed_existing`).

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::import::classify::{self, Contents};

/// Files read at most per item: beyond this, the type can already be guessed (the
/// displayed size is then a minimum).
const MAX_FILES_PER_ITEM: usize = 300;
/// Depth of the filing folders explored ("Médias/Films/…").
const MAX_DEPTH: usize = 4;
/// .torrent files read at most for an analysis.
const MAX_TORRENTS: usize = 1_000;
/// Maximum size of a .torrent read.
const MAX_TORRENT_BYTES: u64 = 10 * 1024 * 1024;
/// Time allowed for checking the neighboring .torrent files: beyond this, the user
/// chooses by themselves (use this .torrent, another, or generate one).
const CHECK_BUDGET: Duration = Duration::from_secs(4);

/// Subfolders that belong to a work: a folder made up of them
/// for half is not a simple filing folder.
const PART_WORDS: [&str; 24] = [
    "saison",
    "season",
    "series",
    "disc",
    "disque",
    "cd",
    "dvd",
    "extras",
    "bonus",
    "featurettes",
    "subs",
    "sous",
    "subtitles",
    "bin",
    "data",
    "game",
    "redist",
    "commonredist",
    "support",
    "binaries",
    "content",
    "engine",
    "plugins",
    "covers",
];

/// A work found: a subfolder or a file.
#[derive(Debug, Clone, Serialize)]
pub struct Item {
    /// Path in the analyzed folder, with "/" ("Films/Dune").
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub files: usize,
    pub videos: usize,
    pub bytes: u64,
    /// Guessed type ("film", "serie", "jeu"…).
    pub category: &'static str,
    /// Too many files: not all of them were read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    /// The .torrent stored next to it (or inside), checked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub torrent: Option<Nearby>,
}

/// The neighboring .torrent of a work and what the check says about it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Nearby {
    pub file: PathBuf,
    /// "ok" (all its files are there, right sizes), "partiel"
    /// (some), "different" (none: it is other content),
    /// "non-verifie" (check too long, the user decides).
    pub state: &'static str,
    pub found: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct Analysis {
    pub items: Vec<Item>,
    pub ms: u64,
    /// Items already read (size, type from the files), out of `items`.
    pub described: usize,
    /// Everything is read and the neighboring .torrent files are checked.
    pub done: bool,
}

/// The work found for an added .torrent.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Match {
    pub torrent: PathBuf,
    /// Name written in the .torrent.
    pub name: String,
    /// Work found (or chosen), by its path in the folder.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item: Option<String>,
    /// How: "nom" (same name and files present), "fichiers"
    /// (other name, same files), "manuel" (chosen by the user).
    pub how: &'static str,
    /// Files of the .torrent present with the right size, out of `total`.
    pub found: usize,
    pub total: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

/// Analyzes `dir`: its works, their type and their neighboring .torrent. `None` if
/// the folder is unreadable. Only the tests use it.
#[cfg(test)]
pub fn analyse(dir: &Path) -> Option<Analysis> {
    let start = Instant::now();
    let mut items = items(dir)?;
    check_nearby(dir, &mut items, Instant::now() + CHECK_BUDGET);
    Some(Analysis {
        described: items.len(),
        items,
        ms: start.elapsed().as_millis() as u64,
        done: true,
    })
}

/// Analyses in progress or recently finished, per folder.
static JOBS: std::sync::LazyLock<Mutex<HashMap<PathBuf, Arc<Mutex<Job>>>>> =
    std::sync::LazyLock::new(Default::default);
/// A finished analysis is still served for this long (refresh, associate).
const JOB_KEEP: Duration = Duration::from_secs(120);

struct Job {
    analysis: Analysis,
    started: Instant,
    finished: Option<Instant>,
    failed: bool,
}

/// Analyzes `dir` in the background and returns where it stands: the list
/// of works arrives quickly (types guessed from their name), then their
/// sizes and type from the files, then the neighboring .torrent files.
/// The interface asks again as long as `done` is false. `None` if unreadable.
pub fn analyse_live(dir: &Path, fresh: bool) -> Option<Analysis> {
    let job = {
        let mut jobs = JOBS.lock().unwrap_or_else(|e| e.into_inner());
        jobs.retain(|_, j| {
            let j = j.lock().unwrap_or_else(|e| e.into_inner());
            j.finished.is_none_or(|f| f.elapsed() < JOB_KEEP)
        });
        let stale = fresh
            && jobs.get(dir).is_some_and(|j| {
                j.lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .finished
                    .is_some()
            });
        if stale {
            jobs.remove(dir);
        }
        match jobs.get(dir) {
            Some(job) => job.clone(),
            None => {
                let job = Arc::new(Mutex::new(Job {
                    analysis: Analysis {
                        items: Vec::new(),
                        ms: 0,
                        described: 0,
                        done: false,
                    },
                    started: Instant::now(),
                    finished: None,
                    failed: false,
                }));
                jobs.insert(dir.to_owned(), job.clone());
                let (path, running) = (dir.to_owned(), job.clone());
                std::thread::spawn(move || run(&path, &running));
                job
            }
        }
    };
    // A short wait: a local folder answers at once.
    let until = Instant::now() + Duration::from_millis(1500);
    loop {
        {
            let j = job.lock().unwrap_or_else(|e| e.into_inner());
            if j.failed {
                return None;
            }
            if j.analysis.done || Instant::now() >= until {
                let mut a = j.analysis.clone();
                a.ms = j.started.elapsed().as_millis() as u64;
                return Some(a);
            }
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The works of `dir`: those of the analysis in progress, otherwise read.
pub fn known_items(dir: &Path) -> Option<Vec<Item>> {
    let job = JOBS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(dir)
        .cloned();
    if let Some(job) = job {
        let j = job.lock().unwrap_or_else(|e| e.into_inner());
        if j.analysis.done {
            return Some(j.analysis.items.clone());
        }
    }
    items(dir)
}

fn run(dir: &Path, job: &Mutex<Job>) {
    let lock = || job.lock().unwrap_or_else(|e| e.into_inner());
    let Some(paths) = discover(dir) else {
        let mut j = lock();
        j.failed = true;
        j.finished = Some(Instant::now());
        return;
    };
    lock().analysis.items = paths.iter().map(|p| sketch(dir, p)).collect();
    in_parallel_indexed(&paths, |i, p| {
        let item = describe(dir, p);
        let mut j = lock();
        j.analysis.items[i] = item;
        j.analysis.described += 1;
    });
    let mut items = lock().analysis.items.clone();
    check_nearby(dir, &mut items, Instant::now() + CHECK_BUDGET);
    let mut j = lock();
    j.analysis.items = items;
    j.analysis.done = true;
    j.finished = Some(Instant::now());
}

/// A work before reading its files: its type from its name.
fn sketch(root: &Path, path: &Path) -> Item {
    let name = crate::shares::folder_name(path);
    Item {
        path: relative(root, path),
        category: classify::by_name(&name)
            .unwrap_or(veldra_core::listing::Category::Other)
            .as_str(),
        dir: path.extension().is_none(),
        files: 0,
        videos: 0,
        bytes: 0,
        partial: false,
        torrent: None,
        name,
    }
}

/// Works of `dir` and their type. `None` if unreadable.
pub fn items(dir: &Path) -> Option<Vec<Item>> {
    let paths = discover(dir)?;
    Some(in_parallel(&paths, |p| describe(dir, p)))
}

/// Path of a work in the folder, with "/".
fn relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// Path of a work ("Films/Dune") under `root`; `None` if it leaves the
/// folder or is not a simple path.
pub fn resolve(root: &Path, rel: &str) -> Option<PathBuf> {
    let mut out = root.to_path_buf();
    for part in rel.split('/') {
        let mut parts = Path::new(part).components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(p)), None) => out.push(p),
            _ => return None,
        }
    }
    Some(out)
}

/// The works: we descend into the filing folders (which
/// contain only work subfolders), not into the works.
fn discover(root: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut level = crate::shares::library_items(root)?;
    // Level by level, each folder read in parallel.
    for depth in 1..=MAX_DEPTH {
        if level.is_empty() {
            break;
        }
        let children = in_parallel(&level, |p| {
            (depth < MAX_DEPTH && p.is_dir())
                .then(|| sorting_folder(p))
                .flatten()
        });
        let mut next = Vec::new();
        for (path, sub) in level.into_iter().zip(children) {
            match sub {
                Some(sub) => next.extend(sub),
                None => out.push(path),
            }
        }
        level = next;
    }
    out.extend(level);
    out.sort();
    out.truncate(crate::shares::MAX_LIBRARY_ITEMS);
    Some(out)
}

/// The subfolders of `dir` if it is a filing folder: no
/// file of its own, and subfolders that are not parts of the same
/// work (seasons, discs, game data…).
fn sorting_folder(dir: &Path) -> Option<Vec<PathBuf>> {
    let children = crate::shares::library_items(dir)?;
    if children.is_empty() || children.iter().any(|c| !c.is_dir()) {
        return None;
    }
    // One work part among other subfolders ("Game of Thrones"
    // in Séries/) is not enough: at least half are needed.
    let parts = children.iter().filter(|c| {
        let name = crate::shares::folder_name(c).to_lowercase();
        let first = name
            .split(|c: char| !c.is_alphanumeric())
            .find(|w| !w.is_empty())
            .unwrap_or_default();
        let season = first.len() >= 2
            && first.starts_with('s')
            && first[1..].chars().all(|c| c.is_ascii_digit());
        season || PART_WORDS.contains(&first)
    });
    let parts = parts.count();
    // Episodes each stored in its own folder ("Dragon Ball 018",
    // "Dragon Ball 019"…): same name apart from the numbers.
    let mut stems: HashMap<String, usize> = HashMap::new();
    for c in &children {
        *stems
            .entry(stem(&crate::shares::folder_name(c)))
            .or_default() += 1;
    }
    let episodes = children.len() >= 3 && stems.values().any(|n| n * 2 >= children.len());
    (parts * 2 < children.len() && !episodes).then_some(children)
}

/// A name without its numbers or episode marks ("Dragon Ball E018"
/// → "dragon ball").
fn stem(name: &str) -> String {
    name.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .filter(|w| {
            let digits = w.trim_start_matches(['e', 'p', 's']);
            !(w.chars().all(|c| c.is_ascii_digit())
                || (!digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()))
                || ["ep", "episode", "épisode", "part", "partie", "vol"].contains(w))
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Reads the items on several threads: a network disk (mergerfs, NAS)
/// answers slowly to each file, but in parallel.
fn in_parallel<T: Send + Sync, R: Send>(list: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    in_parallel_indexed(list, |_, t| f(t))
}

fn in_parallel_indexed<T: Send + Sync, R: Send>(
    list: &[T],
    f: impl Fn(usize, &T) -> R + Sync,
) -> Vec<R> {
    let threads = std::thread::available_parallelism()
        .map_or(4, |n| n.get())
        .saturating_mul(4)
        .clamp(8, 32)
        .min(list.len().max(1));
    let next = AtomicUsize::new(0);
    let out: Mutex<Vec<Option<R>>> = Mutex::new(list.iter().map(|_| None).collect());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(one) = list.get(i) else { break };
                let r = f(i, one);
                out.lock().unwrap_or_else(|e| e.into_inner())[i] = Some(r);
            });
        }
    });
    out.into_inner()
        .unwrap_or_else(|e| e.into_inner())
        .into_iter()
        .flatten()
        .collect()
}

fn describe(root: &Path, path: &Path) -> Item {
    let name = crate::shares::folder_name(path);
    let mut contents = Contents::default();
    let mut files = 0;
    let mut bytes = 0;
    let mut partial = false;
    let dir = path.is_dir();
    if dir {
        let walker = walkdir::WalkDir::new(path)
            .into_iter()
            .filter_entry(|e| e.depth() == 0 || !e.file_name().to_string_lossy().starts_with('.'));
        for entry in walker.filter_map(Result::ok) {
            if !entry.file_type().is_file() {
                continue;
            }
            if files >= MAX_FILES_PER_ITEM {
                partial = true;
                break;
            }
            let len = entry.metadata().map_or(0, |m| m.len());
            contents.add(&entry.file_name().to_string_lossy(), len);
            files += 1;
            bytes += len;
        }
    } else {
        let len = std::fs::metadata(path).map_or(0, |m| m.len());
        contents.add(&name, len);
        files = 1;
        bytes = len;
    }
    Item {
        path: relative(root, path),
        category: classify::guess(&name, &contents).as_str(),
        videos: contents.videos(),
        name,
        dir,
        files,
        bytes,
        partial,
        torrent: None,
    }
}

fn is_torrent(path: &Path) -> bool {
    path.extension()
        .is_some_and(|x| x.eq_ignore_ascii_case("torrent"))
}

/// .torrent files of a folder (without descending).
fn torrents_of(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| is_torrent(p) && p.is_file())
                .collect()
        })
        .unwrap_or_default()
}

/// Checks the .torrent stored next to each work (in its parent
/// folder, or in the work's folder): the one that has its files.
fn check_nearby(root: &Path, items: &mut [Item], deadline: Instant) {
    // The folders to search, then each .torrent read only once.
    let mut dirs: Vec<PathBuf> = Vec::new();
    for item in items.iter() {
        let Some(path) = resolve(root, &item.path) else {
            continue;
        };
        if let Some(parent) = path.parent() {
            dirs.push(parent.to_owned());
        }
        if item.dir {
            dirs.push(path);
        }
    }
    dirs.sort();
    dirs.dedup();
    let files: Vec<PathBuf> = in_parallel(&dirs, |d| torrents_of(d))
        .into_iter()
        .flatten()
        .take(MAX_TORRENTS)
        .collect();
    let read: Vec<Option<Described>> = in_parallel(&files, |f| read(f).ok());
    let mut by_dir: HashMap<PathBuf, Vec<(PathBuf, Described)>> = HashMap::new();
    for (file, described) in files.into_iter().zip(read) {
        if let (Some(d), Some(parent)) = (described, file.parent().map(Path::to_owned)) {
            if !d.private {
                by_dir.entry(parent).or_default().push((file, d));
            }
        }
    }
    let late = std::sync::atomic::AtomicBool::new(false);
    let found: Vec<Option<Nearby>> = in_parallel(items, |item| {
        let path = resolve(root, &item.path)?;
        let near = path
            .parent()
            .and_then(|p| by_dir.get(p))
            .into_iter()
            .flatten()
            .chain(by_dir.get(&path).into_iter().flatten());
        // The .torrent with the same name (file or name written inside) first,
        // then those that have its files.
        let named = |file: &Path, t: &Described| {
            t.name == item.name
                || file
                    .file_stem()
                    .is_some_and(|s| s.to_string_lossy() == item.name)
                || file.parent() == Some(path.as_path())
        };
        let mut candidates: Vec<&(PathBuf, Described)> = near.collect();
        candidates.sort_by_key(|(file, t)| !named(file, t));
        let mut best: Option<Nearby> = None;
        for (file, t) in candidates {
            let same_name = named(file, t);
            if !same_name && (t.total > item.bytes || t.single == item.dir) {
                continue;
            }
            if late.load(Ordering::Relaxed) || Instant::now() > deadline {
                late.store(true, Ordering::Relaxed);
                if same_name && best.is_none() {
                    best = Some(Nearby {
                        file: file.clone(),
                        state: "non-verifie",
                        found: 0,
                        total: t.files.len(),
                    });
                }
                break;
            }
            let n = present(root, item, t);
            let state = if n == t.files.len() {
                "ok"
            } else if n > 0 {
                "partiel"
            } else if same_name {
                "different"
            } else {
                continue;
            };
            let better = match &best {
                None => true,
                Some(b) => n > b.found,
            };
            if better {
                best = Some(Nearby {
                    file: file.clone(),
                    state,
                    found: n,
                    total: t.files.len(),
                });
            }
            if state == "ok" {
                break;
            }
        }
        best
    });
    for (item, nearby) in items.iter_mut().zip(found) {
        item.torrent = nearby;
    }
}

/// What a .torrent describes.
struct Described {
    name: String,
    /// A single file (`name`), or files stored in a folder.
    single: bool,
    /// Relative path and size of each file, the largest first.
    files: Vec<(PathBuf, u64)>,
    total: u64,
    private: bool,
}

fn read(file: &Path) -> Result<Described, String> {
    let bad = || "ce fichier n'est pas un .torrent valide".to_string();
    let size = std::fs::metadata(file).map_err(|e| e.to_string())?.len();
    if size > MAX_TORRENT_BYTES {
        return Err("fichier .torrent trop gros".into());
    }
    let raw = std::fs::read(file).map_err(|e| e.to_string())?;
    let meta = librqbit::torrent_from_bytes(&raw).map_err(|_| bad())?;
    let info = &meta.info.data;
    let name = info
        .name
        .as_ref()
        .map(|n| String::from_utf8_lossy(n.as_ref()).into_owned())
        .unwrap_or_default();
    let mut files: Vec<(PathBuf, u64)> = match &info.files {
        Some(list) => list
            .iter()
            .map(|f| {
                let rel: PathBuf = f
                    .path
                    .iter()
                    .map(|p| String::from_utf8_lossy(p.as_ref()).into_owned())
                    .collect();
                (rel, f.length)
            })
            .collect(),
        None => vec![(PathBuf::from(&name), info.length.unwrap_or(0))],
    };
    // A path that leaves the folder ("..", absolute) is never followed.
    if files
        .iter()
        .any(|(rel, _)| rel.components().any(|c| !matches!(c, Component::Normal(_))))
    {
        return Err(bad());
    }
    files.sort_by_key(|f| std::cmp::Reverse(f.1));
    Ok(Described {
        single: info.files.is_none(),
        total: files.iter().map(|(_, n)| n).sum(),
        name,
        files,
        private: info.private,
    })
}

/// Files of the .torrent present in the work `item` of folder `root`,
/// with the right size. The largest is missing: we stop there.
fn present(root: &Path, item: &Item, t: &Described) -> usize {
    let Some(path) = resolve(root, &item.path) else {
        return 0;
    };
    if t.single {
        // Single file: the engine looks for it under its name, next to it.
        let same = !item.dir
            && item.name == t.name
            && std::fs::metadata(&path).is_ok_and(|m| m.len() == t.total);
        return usize::from(same);
    }
    if !item.dir {
        return 0;
    }
    let mut found = 0;
    for (i, (rel, len)) in t.files.iter().enumerate() {
        let ok = std::fs::metadata(path.join(rel)).is_ok_and(|m| m.is_file() && m.len() == *len);
        if ok {
            found += 1;
        } else if i == 0 {
            return 0;
        }
    }
    found
}

/// Finds the work of each .torrent (or verifies the one chosen by
/// hand): same name first, then the work that has its files.
pub fn associate(
    root: &Path,
    items: &[Item],
    torrents: &[(PathBuf, Option<String>)],
) -> Vec<Match> {
    torrents
        .iter()
        .map(|(file, chosen)| {
            let mut out = Match {
                torrent: file.clone(),
                name: String::new(),
                item: None,
                how: "",
                found: 0,
                total: 0,
                error: None,
            };
            let t = match read(file) {
                Ok(t) => t,
                Err(e) => {
                    out.error = Some(e);
                    return out;
                }
            };
            out.name = t.name.clone();
            out.total = t.files.len();
            if t.private {
                out.error =
                    Some("ce .torrent est privé (tracker privé) : il n'est pas partagé".into());
                return out;
            }
            if let Some(path) = chosen {
                let Some(item) = items.iter().find(|i| &i.path == path) else {
                    out.error = Some("cet élément n'est plus dans le dossier".into());
                    return out;
                };
                out.item = Some(item.path.clone());
                out.how = "manuel";
                out.found = present(root, item, &t);
                if t.single && item.name != t.name {
                    out.error = Some(format!(
                        "ce .torrent attend un fichier nommé « {} » : renommez-le ou laissez Veldra Mesh générer le torrent",
                        t.name
                    ));
                } else if out.found == 0 {
                    out.error = Some("aucun fichier de ce .torrent n'est dans cet élément".into());
                }
                return out;
            }
            let named = items
                .iter()
                .filter(|i| i.name == t.name)
                .map(|i| (present(root, i, &t), i))
                .filter(|(n, _)| *n > 0)
                .max_by_key(|(n, _)| *n);
            if let Some((found, item)) = named {
                out.item = Some(item.path.clone());
                out.how = "nom";
                out.found = found;
                return out;
            }
            // Other name: the large enough work that has the most of its files.
            let best = items
                .iter()
                .filter(|i| i.dir && !t.single && i.bytes >= t.total)
                .map(|i| (present(root, i, &t), i))
                .filter(|(n, _)| *n > 0)
                .max_by_key(|(n, _)| *n);
            if let Some((found, item)) = best {
                out.item = Some(item.path.clone());
                out.how = "fichiers";
                out.found = found;
            }
            out
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::maketorrent::{create, Progress};

    fn write(path: &Path, len: usize) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![7u8; len]).unwrap();
    }

    #[test]
    fn parses_filing_folders_and_neighboring_torrents() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("Téléchargements");
        let other = dir.path().join("ailleurs");
        // Films/ and Séries/ are filing folders; a series
        // stored in seasons stays a single work.
        write(&root.join("Films/Dune.2024.1080p/Dune.mkv"), 5000);
        write(&root.join("Films/Oppenheimer.2023/Opp.mkv"), 6000);
        for e in 1..=4 {
            write(
                &root.join(format!("Séries/Fallout.S02.1080p/e0{e}.mkv")),
                1000 + e,
            );
        }
        write(&root.join("Séries/Arcane/Saison 1/e01.mkv"), 900);
        write(&root.join("Séries/Arcane/Saison 2/e01.mkv"), 901);
        write(&root.join("Sardou - Best Of/01.flac"), 3000);
        write(&root.join("Le Comte.mkv"), 4000);
        // .torrent stored next to the movie: it matches.
        let dune = create(&root.join("Films/Dune.2024.1080p"), &Progress::default()).unwrap();
        std::fs::write(root.join("Films/Dune.2024.1080p.torrent"), &dune.torrent).unwrap();
        // .torrent with the same name as the other movie, but other content.
        write(&other.join("Oppenheimer.2023/Opp.mkv"), 6001);
        let fake = create(&other.join("Oppenheimer.2023"), &Progress::default()).unwrap();
        std::fs::write(root.join("Films/Oppenheimer.2023.torrent"), &fake.torrent).unwrap();
        // The series' torrent, under another name, added by hand.
        for e in 1..=4 {
            write(
                &other.join(format!("Fallout S02 [Team]/e0{e}.mkv")),
                1000 + e,
            );
        }
        let series = create(&other.join("Fallout S02 [Team]"), &Progress::default()).unwrap();
        let series_file = other.join("serie.torrent");
        std::fs::write(&series_file, &series.torrent).unwrap();

        let a = analyse(&root).unwrap();
        let paths: Vec<&str> = a.items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "Films/Dune.2024.1080p",
                "Films/Oppenheimer.2023",
                "Le Comte.mkv",
                "Sardou - Best Of",
                "Séries/Arcane",
                "Séries/Fallout.S02.1080p",
            ]
        );
        let by = |p: &str| a.items.iter().find(|i| i.path == p).unwrap();
        assert_eq!(by("Sardou - Best Of").category, "musique");
        assert_eq!(by("Séries/Arcane").files, 2);
        let dune = by("Films/Dune.2024.1080p").torrent.clone().unwrap();
        assert_eq!((dune.state, dune.found, dune.total), ("ok", 1, 1));
        let opp = by("Films/Oppenheimer.2023").torrent.clone().unwrap();
        assert_eq!(opp.state, "different");
        assert!(by("Le Comte.mkv").torrent.is_none());

        let m = associate(&root, &a.items, &[(series_file.clone(), None)]);
        assert_eq!(m[0].item.as_deref(), Some("Séries/Fallout.S02.1080p"));
        assert_eq!((m[0].how, m[0].found, m[0].total), ("fichiers", 4, 4));
        // Associated by hand to the wrong work: refused, with the reason.
        let m = associate(
            &root,
            &a.items,
            &[(series_file, Some("Sardou - Best Of".into()))],
        );
        assert_eq!(m[0].how, "manuel");
        assert!(m[0].error.is_some());
    }

    /// On a real folder: `VELDRA_PICK_DIR=… cargo test -p veldrad
    /// parses_a_real_folder -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn parses_a_real_folder() {
        let dir = PathBuf::from(std::env::var("VELDRA_PICK_DIR").unwrap());
        let t = Instant::now();
        let paths = discover(&dir).unwrap();
        println!("discovery: {} in {:?}", paths.len(), t.elapsed());
        let t = Instant::now();
        let mut items = in_parallel(&paths, |p| describe(&dir, p));
        println!("description: {:?}", t.elapsed());
        let t = Instant::now();
        check_nearby(&dir, &mut items, Instant::now() + CHECK_BUDGET);
        println!("neighboring .torrent files: {:?}", t.elapsed());
        let a = analyse(&dir).unwrap();
        let mut by_type: std::collections::BTreeMap<&str, usize> = Default::default();
        for i in &a.items {
            *by_type.entry(i.category).or_default() += 1;
        }
        println!("{} items in {} ms: {by_type:?}", a.items.len(), a.ms);
        let mut tops: std::collections::BTreeMap<(String, &str), (usize, usize)> =
            Default::default();
        for i in &a.items {
            let top = i.path.split('/').next().unwrap_or_default().to_string();
            let e = tops.entry((top, i.category)).or_default();
            e.0 += 1;
            e.1 += i.files;
        }
        println!("{tops:?}");
        for i in a
            .items
            .iter()
            .filter(|i| i.path.starts_with("Serie_Anime"))
            .step_by(25)
        {
            let t = i
                .torrent
                .as_ref()
                .map(|t| format!(" [.torrent {} {}/{}]", t.state, t.found, t.total));
            println!("  {:9} {}{}", i.category, i.path, t.unwrap_or_default());
        }
    }

    /// Like the interface: the list first, then the analysis in the background.
    #[test]
    #[ignore]
    fn parses_a_real_folder_in_background() {
        let dir = PathBuf::from(std::env::var("VELDRA_PICK_DIR").unwrap());
        let t = Instant::now();
        let mut a = analyse_live(&dir, true).unwrap();
        println!(
            "1re réponse en {:?} : {} éléments, {} lus",
            t.elapsed(),
            a.items.len(),
            a.described
        );
        while !a.done {
            std::thread::sleep(Duration::from_secs(1));
            a = analyse_live(&dir, false).unwrap();
        }
        let near: Vec<_> = a
            .items
            .iter()
            .filter_map(|i| i.torrent.as_ref().map(|n| (i.path.clone(), n.state)))
            .collect();
        println!("done in {:?}; neighboring .torrent files: {near:?}", t.elapsed());
        let t = Instant::now();
        let again = analyse_live(&dir, false).unwrap();
        println!("asked again: {:?}, done={}", t.elapsed(), again.done);
    }

    #[test]
    fn path_never_escapes_the_folder() {
        let root = Path::new("/d");
        assert_eq!(
            resolve(root, "Films/Dune"),
            Some(PathBuf::from("/d/Films/Dune"))
        );
        assert_eq!(resolve(root, "../etc"), None);
        assert_eq!(resolve(root, "Films//Dune"), None);
        assert_eq!(resolve(root, "/etc"), None);
    }
}
