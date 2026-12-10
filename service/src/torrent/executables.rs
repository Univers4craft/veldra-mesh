//! Executables in a torrent (issue #25).
//!
//! Veldra Mesh never opens a downloaded file, but a torrent
//! presented as a movie or a series that contains an `.exe`, a `.scr` or
//! a `.lnk` shortcut is almost always a trap. We therefore warn:
//!
//! - as soon as the list of files is known (metadata received), the
//!   guard below spots the executables and reads the category of the listing
//!   in the catalog (same fingerprint);
//! - outside "Software" and "Game", it is an alert, shown in
//!   Downloads and on the listing; with no known listing (magnet pasted by
//!   hand), too;
//! - if the option is enabled (Settings > Downloads, enabled by
//!   default), the download is paused only once, as if
//!   the user had clicked Pause: if they resume it, we no longer touch it,
//!   even after a restart;
//! - "View files" on a listing gives the same analysis before any
//!   download (metadata requested from peers, nothing is downloaded).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use base64::Engine as _;
use librqbit::ManagedTorrent;
use serde::Serialize;
use veldra_core::settings::Settings;

use super::export::Export;
use super::Engine;
use crate::bencode::{self, Value};
use crate::catalogue::Readers;

/// Extensions that launch a program or a script when the
/// file is opened (mostly Windows, Linux and Android too).
const EXTENSIONS: &[&str] = &[
    // Windows: programs, installers, control panel libraries.
    "exe",
    "msi",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "msp",
    "com",
    "scr",
    "pif",
    "cpl",
    "dll",
    "sys",
    "drv",
    "ocx",
    // Shortcuts and links that run a command.
    "lnk",
    "url",
    "scf",
    "inf",
    "settingcontent-ms",
    "library-ms",
    // Windows scripts.
    "bat",
    "cmd",
    "ps1",
    "psm1",
    "psd1",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "msc",
    "reg",
    "chm",
    // Cross-platform.
    "jar",
    "py",
    "pyw",
    // Linux: scripts, programs, packages.
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "run",
    "bin",
    "appimage",
    "desktop",
    "deb",
    "rpm",
    "elf",
    "out",
    "flatpakref",
    "snap",
    // macOS: applications, installers, scripts.
    "app",
    "dmg",
    "pkg",
    "mpkg",
    "command",
    "tool",
    "terminal",
    "scpt",
    "applescript",
    "workflow",
    "kext",
    "dylib",
    // Android.
    "apk",
    "xapk",
    "apks",
];

/// Names kept for display; beyond that, only the count matters.
const SHOWN: usize = 5;
/// Guard frequency.
const TICK: Duration = Duration::from_secs(5);

/// True if this file launches something when it is opened.
///
/// Every form the name can take on disk is examined: the whole
/// name (Linux and macOS keep the ":"), and each piece separated by
/// ":" (Windows stores `Codec.exe:stream` as `Codec.exe`, with an
/// NTFS stream). Trailing dots and spaces are removed, as
/// Windows does (`Codec.exe.`, `Codec.exe  `).
pub fn is_executable(path: &str) -> bool {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    std::iter::once(name)
        .chain(name.split(':'))
        .any(has_program_extension)
}

fn has_program_extension(name: &str) -> bool {
    let name = name.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => {
            EXTENSIONS.contains(&ext.to_ascii_lowercase().as_str())
        }
        _ => false,
    }
}

/// Categories where an executable is normal.
pub fn expected_in(category: &str) -> bool {
    matches!(category, "logiciel" | "jeu")
}

/// Executables found in a torrent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    /// The first ones, with the path inside the torrent.
    pub names: Vec<String>,
    pub total: u32,
}

/// File of a torrent: path and "executable" attribute (BEP 47).
pub type Entry = (String, bool);

impl Found {
    pub fn of<I: IntoIterator<Item = Entry>>(entries: I) -> Self {
        let mut found = Self::default();
        for (p, _) in entries
            .into_iter()
            .filter(|(p, flagged)| *flagged || is_executable(p))
        {
            found.total += 1;
            if found.names.len() < SHOWN {
                found.names.push(p);
            }
        }
        found
    }

    pub fn is_empty(&self) -> bool {
        self.total == 0
    }
}

/// What the interface displays for a download.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    #[serde(flatten)]
    pub found: Found,
    /// Category of the listing, if known.
    pub category: Option<String>,
    /// Unexpected for this category: to be flagged in red.
    pub unexpected: bool,
    /// Paused by the guard (the user can resume).
    pub auto_paused: bool,
}

impl Alert {
    pub fn new(found: Found, category: Option<String>) -> Self {
        let unexpected = !category.as_deref().is_some_and(expected_in);
        Self {
            found,
            category,
            unexpected,
            auto_paused: false,
        }
    }
}

/// Guard state: alerts in memory, and downloads already handled
/// (kept on disk so as to never pause again what
/// the user has resumed).
pub struct Guard {
    alerts: BTreeMap<String, Alert>,
    /// Fingerprints already examined during this session.
    seen: BTreeSet<String>,
    paused_once: BTreeSet<String>,
    file: PathBuf,
}

impl Guard {
    pub fn load(file: PathBuf) -> Self {
        let paused_once = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            alerts: BTreeMap::new(),
            seen: BTreeSet::new(),
            paused_once,
            file,
        }
    }

    pub fn alert(&self, id: &str) -> Option<Alert> {
        self.alerts.get(id).cloned()
    }

    fn save(&self) {
        match serde_json::to_vec(&self.paused_once) {
            Ok(raw) => {
                if let Err(e) = veldra_core::fsutil::write_private(&self.file, &raw) {
                    eprintln!("executables: could not save: {e}");
                }
            }
            Err(e) => eprintln!("executables: {e}"),
        }
    }

    /// Forgets a removed download.
    pub fn forget(&mut self, id: &str) {
        self.alerts.remove(id);
        self.seen.remove(id);
        if self.paused_once.remove(id) {
            self.save();
        }
    }
}

pub fn guard_file(torrents_dir: &Path) -> PathBuf {
    torrents_dir.join("veldra-executables.json")
}

/// Files of a torrent whose metadata we have (without the padding
/// files).
fn paths_of(h: &ManagedTorrent) -> Option<Vec<Entry>> {
    h.with_metadata(|m| {
        m.file_infos
            .iter()
            .filter(|f| !f.attrs.padding)
            .map(|f| {
                (
                    f.relative_filename.to_string_lossy().into_owned(),
                    f.attrs.executable,
                )
            })
            .collect()
    })
    .ok()
}

/// Starts the guard: every 5 s, examines the downloads whose
/// file list has just arrived.
pub fn start(engine: Engine, readers: Readers, settings: Arc<RwLock<Settings>>) {
    let _ = thread::Builder::new()
        .name("executables".into())
        .spawn(move || loop {
            let pause = settings.read().map(|s| s.pause_executables).unwrap_or(true);
            check(&engine, pause, |hash| {
                readers.heavy().category_of_hash(hash).ok().flatten()
            });
            thread::sleep(TICK);
        });
}

/// One pass of the guard. `category`: category of the listing for a fingerprint.
pub(super) fn check(engine: &Engine, pause: bool, category: impl Fn(&str) -> Option<String>) {
    let guard = engine.exe_guard();
    for (id, h) in engine.downloads() {
        if guard
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .seen
            .contains(&id)
        {
            continue;
        }
        // Files being verified: the pause would not take,
        // we will come back.
        if matches!(
            h.stats().state,
            librqbit::TorrentStatsState::Initializing { .. }
        ) {
            continue;
        }
        // Metadata not received yet: we will come back.
        let Some(paths) = paths_of(&h) else { continue };
        let found = Found::of(paths);
        let mut alert = (!found.is_empty()).then(|| Alert::new(found, category(&id)));
        let finished = h.stats().finished;
        let mut g = guard.lock().unwrap_or_else(|e| e.into_inner());
        g.seen.insert(id.clone());
        let Some(a) = alert.as_mut() else { continue };
        if a.unexpected && pause && !finished && !g.paused_once.contains(&id) {
            drop(g);
            match engine.pause(&id) {
                Ok(()) => a.auto_paused = true,
                Err(e) => eprintln!("executables: could not pause: {e:#}"),
            }
            g = guard.lock().unwrap_or_else(|e| e.into_inner());
            g.paused_once.insert(id.clone());
            g.save();
        }
        g.alerts.insert(id, alert.expect("alert present"));
    }
}

/// Answer of "View files" on a listing.
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Contents {
    #[serde(rename = "recherche")]
    Search,
    #[serde(rename = "pret")]
    Ready {
        name: String,
        files: u32,
        #[serde(flatten)]
        found: Found,
    },
    #[serde(rename = "erreur")]
    Error {
        code: &'static str,
        detail: String,
    },
}

impl Engine {
    /// Files of a magnet's torrent, without downloading anything. To ask again
    /// as long as the answer is "recherche" (same search as
    /// "Generate a .torrent").
    pub fn torrent_contents(&self, magnet: &str) -> Contents {
        match self.export_torrent(magnet) {
            Export::Search => Contents::Search,
            Export::Error { code, detail } => Contents::Error { code, detail },
            Export::Ready { name, torrent } => {
                let listed = base64::engine::general_purpose::STANDARD
                    .decode(torrent)
                    .map_err(anyhow::Error::from)
                    .and_then(|raw| files_in_torrent(&raw));
                match listed {
                    Ok(paths) => Contents::Ready {
                        name,
                        files: paths.len() as u32,
                        found: Found::of(paths),
                    },
                    Err(e) => Contents::Error {
                        code: "moteur",
                        detail: format!("{e:#}"),
                    },
                }
            }
        }
    }
}

/// BEP 47 attribute: `x` executable, `p` padding.
fn attr_has(d: &BTreeMap<Vec<u8>, Value>, flag: u8) -> bool {
    matches!(d.get(b"attr".as_slice()), Some(Value::Bytes(a)) if a.contains(&flag))
}

/// Files of a .torrent (a single file: its name), with the
/// "executable" attribute. Padding files are ignored.
pub fn files_in_torrent(raw: &[u8]) -> anyhow::Result<Vec<Entry>> {
    let Value::Dict(root) = bencode::decode(raw)? else {
        anyhow::bail!(".torrent illisible");
    };
    let Some(Value::Dict(info)) = root.get(b"info".as_slice()) else {
        anyhow::bail!(".torrent sans partie « info »");
    };
    let text = |v: &Value| match v {
        Value::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
        _ => None,
    };
    let name = info
        .get(b"name".as_slice())
        .and_then(text)
        .unwrap_or_default();
    let Some(Value::List(files)) = info.get(b"files".as_slice()) else {
        return Ok(vec![(name, attr_has(info, b'x'))]);
    };
    Ok(files
        .iter()
        .filter_map(|f| match f {
            Value::Dict(f) if attr_has(f, b'p') => None,
            Value::Dict(f) => match f.get(b"path".as_slice()) {
                Some(Value::List(parts)) => {
                    let parts: Vec<String> = parts.iter().filter_map(text).collect();
                    Some((format!("{name}/{}", parts.join("/")), attr_has(f, b'x')))
                }
                _ => None,
            },
            _ => None,
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_executables() {
        for p in [
            "Film.2024.1080p/setup.exe",
            "Film.2024.1080p.mkv.exe",
            "Codec\\INSTALL.MSI",
            "lisez-moi.lnk",
            "x/lancer.bat",
            "script.ps1",
            "Jouer.scr",
            "app.AppImage",
            "a.vbs ",
            "Film/installer.sh",
            "Film/Lecteur.dmg",
            "Film/Codec.pkg",
            "Film/Ouvrir.command",
            "Film/paquet.deb",
            "Film/paquet.rpm",
            "Film/outil.run",
            "Film/lecteur.jar",
            "Film/appli.apk",
            "Film/Codec.exe.",
            "Film/Codec.exe . .",
            "Film/Codec.exe  ",
            "Film/Codec.exe:flux",
            "Film\\Codec.EXE:Zone.Identifier:$DATA",
            // Linux and macOS: ":" is a character like any other.
            "Film/x:setup.sh",
            "Film/a:b.apk",
        ] {
            assert!(is_executable(p), "{p}");
        }
        for p in [
            "Film.2024.1080p.mkv",
            "Film/Sample.mp4",
            "sous-titres.srt",
            "cover.jpg",
            "exe",
            ".exe",
            "Le.film.exe.mkv",
            "NFO.txt",
            "Film/Bonus:making-of.mkv",
        ] {
            assert!(!is_executable(p), "{p}");
        }
    }

    #[test]
    fn alert_by_category() {
        let found = Found::of([
            ("Film/film.mkv".into(), false),
            ("Film/setup.exe".into(), false),
        ]);
        assert_eq!(found.total, 1);
        assert!(Alert::new(found.clone(), Some("film".into())).unexpected);
        assert!(Alert::new(found.clone(), Some("serie".into())).unexpected);
        assert!(Alert::new(found.clone(), Some("musique".into())).unexpected);
        assert!(Alert::new(found.clone(), None).unexpected, "unknown listing");
        assert!(!Alert::new(found.clone(), Some("logiciel".into())).unexpected);
        assert!(!Alert::new(found, Some("jeu".into())).unexpected);
    }

    #[test]
    fn names_limited_but_everything_counts() {
        let found = Found::of((0..12).map(|i| (format!("x/{i}.exe"), false)));
        assert_eq!(found.total, 12);
        assert_eq!(found.names.len(), SHOWN);
    }

    #[test]
    fn bit_executable_sans_extension() {
        // Linux / macOS: a binary with no extension, marked "x" in the torrent.
        let found = Found::of([
            ("Film/lecteur".into(), true),
            ("Film/film.mkv".into(), false),
        ]);
        assert_eq!(found.names, vec!["Film/lecteur".to_string()]);
    }

    #[test]
    fn files_of_a_torrent() {
        let multi = b"d4:infod5:filesld6:lengthi1e4:pathl4:film8:film.mkveed6:lengthi1e4:pathl9:setup.exeeed4:attr1:x6:lengthi1e4:pathl7:lecteureed4:attr1:p6:lengthi1e4:pathl4:.pad1:0eee4:name3:Dos12:piece lengthi16384e6:pieces0:ee";
        assert_eq!(
            files_in_torrent(multi).unwrap(),
            vec![
                ("Dos/film/film.mkv".to_string(), false),
                ("Dos/setup.exe".to_string(), false),
                ("Dos/lecteur".to_string(), true),
            ]
        );
        let found = Found::of(files_in_torrent(multi).unwrap());
        assert_eq!(found.total, 2);
        let single = b"d4:infod6:lengthi1e4:name9:setup.exe12:piece lengthi16384e6:pieces0:ee";
        assert_eq!(
            files_in_torrent(single).unwrap(),
            vec![("setup.exe".to_string(), false)]
        );
        assert!(files_in_torrent(b"pas un torrent").is_err());
    }

    #[test]
    fn persistent_guard() {
        let dir = tempfile::tempdir().unwrap();
        let file = guard_file(dir.path());
        let mut g = Guard::load(file.clone());
        g.paused_once.insert("ab".into());
        g.save();
        let g = Guard::load(file.clone());
        assert!(g.paused_once.contains("ab"));
        std::fs::write(&file, b"{pas du json").unwrap();
        assert!(Guard::load(file).paused_once.is_empty());
    }

    /// End to end: a "movie" that contains an .exe is paused
    /// only once, the alert is visible in the list, "View
    /// files" flags it, and a resume by the user holds even
    /// after a restart.
    #[test]
    fn movie_with_exe_paused_once() {
        use std::time::{Duration, Instant};
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("src/Film.2024.1080p");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("Film.2024.1080p.mkv"), vec![7u8; 2_000_000]).unwrap();
        std::fs::write(folder.join("Codec-setup.exe"), vec![9u8; 20_000]).unwrap();
        let created =
            crate::maketorrent::create(&folder, &crate::maketorrent::Progress::default()).unwrap();
        let hash = hex::encode(created.info_hash);
        let settings = |dir: &str| {
            let mut s = Settings {
                download_dir: root.path().join(dir).join("dl"),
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
            root.path().join("s/t"),
        )
        .unwrap();
        rt_s.block_on(seeder.seed(&folder, Arc::new(crate::maketorrent::Progress::default())))
            .unwrap();
        let port = seeder.session().listen_addr().unwrap().port();

        let rt = tokio::runtime::Runtime::new().unwrap();
        let torrents = root.path().join("l/t");
        let other = Engine::start_in(
            rt.handle().clone(),
            &settings("l"),
            Vec::new(),
            torrents.clone(),
        )
        .unwrap();
        // Deliberately slow: the guard must run before the download ends.
        other.apply(&Settings {
            download_limit_kib: 16,
            ..settings("l")
        });
        let magnet = format!("magnet:?xt=urn:btih:{hash}&dn=Film");
        let opts = librqbit::AddTorrentOptions {
            initial_peers: Some(vec![([127, 0, 0, 1], port).into()]),
            ..Default::default()
        };
        rt.block_on(
            other
                .session()
                .add_torrent(librqbit::AddTorrent::from_url(magnet.clone()), Some(opts)),
        )
        .unwrap();

        let film = |_: &str| Some("film".to_string());
        let started = Instant::now();
        let alert = loop {
            check(&other, true, film);
            if let Some(a) = other.list().into_iter().find_map(|t| t.executables) {
                break a;
            }
            assert!(started.elapsed() < Duration::from_secs(30), "too long");
            std::thread::sleep(Duration::from_millis(200));
        };
        assert!(alert.unexpected && alert.auto_paused);
        assert_eq!(alert.found.total, 1);
        assert!(alert.found.names[0].ends_with("Codec-setup.exe"));
        assert_eq!(other.list()[0].state, "pause");

        // "View files": metadata already in the engine.
        match other.torrent_contents(&magnet) {
            Contents::Ready { files, found, .. } => {
                assert_eq!(files, 2);
                assert_eq!(found.total, 1);
            }
            c => panic!("{c:?}"),
        }

        // The user resumes: the guard no longer touches it, even when restarted.
        other.resume(&hash).unwrap();
        *other.exe_guard().lock().unwrap() = Guard::load(guard_file(&torrents));
        check(&other, true, film);
        assert_ne!(other.list()[0].state, "pause");

        // A software with an .exe: no red alert, no pause.
        {
            let guard = other.exe_guard();
            let mut g = guard.lock().unwrap();
            g.seen.clear();
            g.paused_once.clear();
        }
        check(&other, true, |_| Some("logiciel".to_string()));
        let a = other.list()[0].executables.clone().unwrap();
        assert!(!a.unexpected && !a.auto_paused);
    }
}
