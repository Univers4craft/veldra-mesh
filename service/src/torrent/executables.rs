//! Exécutables dans un torrent (issue #25).
//!
//! Veldra Mesh n'ouvre jamais un fichier téléchargé, mais un torrent
//! présenté comme un film ou une série qui contient un `.exe`, un `.scr` ou
//! un raccourci `.lnk` est presque toujours un piège. On prévient donc :
//!
//! - dès que la liste des fichiers est connue (métadonnées reçues), le
//!   garde ci-dessous repère les exécutables et lit la catégorie de la fiche
//!   du catalogue (même empreinte) ;
//! - hors « Logiciel » et « Jeu », c'est une alerte, affichée dans
//!   Téléchargements et sur la fiche ; sans fiche connue (magnet collé à la
//!   main), aussi ;
//! - si l'option est active (Réglages > Téléchargements, activée par
//!   défaut), le téléchargement est mis en pause une seule fois, comme si
//!   l'utilisateur avait cliqué sur Pause : s'il le reprend, on n'y touche
//!   plus, même après un redémarrage ;
//! - « Voir les fichiers » sur une fiche donne la même analyse avant tout
//!   téléchargement (métadonnées demandées aux pairs, rien n'est téléchargé).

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

/// Extensions qui lancent un programme ou un script quand on ouvre le
/// fichier (Windows surtout, Linux et Android aussi).
const EXTENSIONS: &[&str] = &[
    // Windows : programmes, installateurs, bibliothèques de panneau.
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
    // Raccourcis et liens qui lancent une commande.
    "lnk",
    "url",
    "scf",
    "inf",
    "settingcontent-ms",
    "library-ms",
    // Scripts Windows.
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
    // Multi-plateforme.
    "jar",
    "py",
    "pyw",
    // Linux : scripts, programmes, paquets.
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
    // macOS : applications, installateurs, scripts.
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

/// Noms gardés pour l'affichage ; au-delà, seul le nombre compte.
const SHOWN: usize = 5;
/// Fréquence du garde.
const TICK: Duration = Duration::from_secs(5);

/// Vrai si ce fichier lance quelque chose quand on l'ouvre.
///
/// Chaque forme que le nom peut prendre sur le disque est examinée : le nom
/// entier (Linux et macOS gardent les « : »), et chaque morceau séparé par
/// « : » (Windows enregistre `Codec.exe:flux` comme `Codec.exe`, avec un
/// flux NTFS). Les points et espaces de fin sont retirés, comme le fait
/// Windows (`Codec.exe.`, `Codec.exe  `).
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

/// Catégories où un exécutable est normal.
pub fn expected_in(category: &str) -> bool {
    matches!(category, "logiciel" | "jeu")
}

/// Exécutables trouvés dans un torrent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    /// Les premiers, chemin dans le torrent compris.
    pub names: Vec<String>,
    pub total: u32,
}

/// Fichier d'un torrent : chemin et attribut « exécutable » (BEP 47).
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

/// Ce que l'interface affiche pour un téléchargement.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Alert {
    #[serde(flatten)]
    pub found: Found,
    /// Catégorie de la fiche, si on la connaît.
    pub category: Option<String>,
    /// Inattendu pour cette catégorie : à signaler en rouge.
    pub unexpected: bool,
    /// Mis en pause par le garde (l'utilisateur peut reprendre).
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

/// État du garde : alertes en mémoire, et téléchargements déjà traités
/// (gardés sur le disque pour ne jamais remettre en pause ce que
/// l'utilisateur a repris).
pub struct Guard {
    alerts: BTreeMap<String, Alert>,
    /// Empreintes déjà examinées pendant cette session.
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

    /// Torrents dont la fiche connue n'annonçait pas de programme : des
    /// pièges, comptés dans la réputation de leur partageur.
    pub fn traps(&self) -> Vec<String> {
        self.alerts
            .iter()
            .filter(|(_, a)| a.unexpected && a.category.is_some())
            .map(|(id, _)| id.clone())
            .collect()
    }

    fn save(&self) {
        match serde_json::to_vec(&self.paused_once) {
            Ok(raw) => {
                if let Err(e) = veldra_core::fsutil::write_private(&self.file, &raw) {
                    eprintln!("exécutables : enregistrement impossible : {e}");
                }
            }
            Err(e) => eprintln!("exécutables : {e}"),
        }
    }

    /// Oublie un téléchargement retiré.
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

/// Fichiers d'un torrent dont on a les métadonnées (sans les fichiers de
/// bourrage).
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

/// Lance le garde : toutes les 5 s, examine les téléchargements dont la
/// liste des fichiers vient d'arriver.
pub fn start(
    engine: Engine,
    readers: Readers,
    catalogue: Arc<std::sync::Mutex<crate::catalogue::Catalogue>>,
    settings: Arc<RwLock<Settings>>,
) {
    let _ = thread::Builder::new()
        .name("executables".into())
        .spawn(move || {
            let mut recorded = BTreeSet::new();
            loop {
                let pause = settings.read().map(|s| s.pause_executables).unwrap_or(true);
                check(&engine, pause, |hash| {
                    readers.get().category_of_hash(hash).ok().flatten()
                });
                // Pièges repérés : notés pour la réputation de leur partageur.
                let traps = engine
                    .exe_guard()
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .traps();
                for hash in traps {
                    if recorded.contains(&hash) {
                        continue;
                    }
                    let now = crate::import::text::now();
                    if let Ok(c) = catalogue.lock() {
                        match c.record_trap(&hash, now) {
                            Ok(()) => {
                                recorded.insert(hash);
                            }
                            Err(e) => eprintln!("réputation : piège non noté : {e}"),
                        }
                    }
                }
                thread::sleep(TICK);
            }
        });
}

/// Un passage du garde. `category` : catégorie de la fiche d'une empreinte.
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
        // Fichiers en cours de vérification : la pause n'y prendrait pas,
        // on repassera.
        if matches!(
            h.stats().state,
            librqbit::TorrentStatsState::Initializing { .. }
        ) {
            continue;
        }
        // Métadonnées pas encore reçues : on repassera.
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
                Err(e) => eprintln!("exécutables : pause impossible : {e:#}"),
            }
            g = guard.lock().unwrap_or_else(|e| e.into_inner());
            g.paused_once.insert(id.clone());
            g.save();
        }
        g.alerts.insert(id, alert.expect("alerte présente"));
    }
}

/// Réponse de « Voir les fichiers » sur une fiche.
#[derive(Debug, Serialize, PartialEq)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum Contents {
    Recherche,
    Pret {
        name: String,
        files: u32,
        #[serde(flatten)]
        found: Found,
    },
    Erreur {
        code: &'static str,
        detail: String,
    },
}

impl Engine {
    /// Fichiers du torrent d'un magnet, sans rien télécharger. À reposer
    /// tant que la réponse est « recherche » (même recherche que
    /// « Générer un .torrent »).
    pub fn torrent_contents(&self, magnet: &str) -> Contents {
        match self.export_torrent(magnet) {
            Export::Recherche => Contents::Recherche,
            Export::Erreur { code, detail } => Contents::Erreur { code, detail },
            Export::Pret { name, torrent } => {
                let listed = base64::engine::general_purpose::STANDARD
                    .decode(torrent)
                    .map_err(anyhow::Error::from)
                    .and_then(|raw| files_in_torrent(&raw));
                match listed {
                    Ok(paths) => Contents::Pret {
                        name,
                        files: paths.len() as u32,
                        found: Found::of(paths),
                    },
                    Err(e) => Contents::Erreur {
                        code: "moteur",
                        detail: format!("{e:#}"),
                    },
                }
            }
        }
    }
}

/// Attribut BEP 47 : `x` exécutable, `p` bourrage.
fn attr_has(d: &BTreeMap<Vec<u8>, Value>, flag: u8) -> bool {
    matches!(d.get(b"attr".as_slice()), Some(Value::Bytes(a)) if a.contains(&flag))
}

/// Fichiers d'un .torrent (un seul fichier : son nom), avec l'attribut
/// « exécutable ». Les fichiers de bourrage sont ignorés.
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
    fn reconnait_les_executables() {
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
            // Linux et macOS : « : » est un caractère comme un autre.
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
    fn alerte_selon_la_categorie() {
        let found = Found::of([
            ("Film/film.mkv".into(), false),
            ("Film/setup.exe".into(), false),
        ]);
        assert_eq!(found.total, 1);
        assert!(Alert::new(found.clone(), Some("film".into())).unexpected);
        assert!(Alert::new(found.clone(), Some("serie".into())).unexpected);
        assert!(Alert::new(found.clone(), Some("musique".into())).unexpected);
        assert!(Alert::new(found.clone(), None).unexpected, "fiche inconnue");
        assert!(!Alert::new(found.clone(), Some("logiciel".into())).unexpected);
        assert!(!Alert::new(found, Some("jeu".into())).unexpected);
    }

    #[test]
    fn noms_limites_mais_tout_compte() {
        let found = Found::of((0..12).map(|i| (format!("x/{i}.exe"), false)));
        assert_eq!(found.total, 12);
        assert_eq!(found.names.len(), SHOWN);
    }

    #[test]
    fn bit_executable_sans_extension() {
        // Linux / macOS : un binaire sans extension, marqué « x » dans le torrent.
        let found = Found::of([
            ("Film/lecteur".into(), true),
            ("Film/film.mkv".into(), false),
        ]);
        assert_eq!(found.names, vec!["Film/lecteur".to_string()]);
    }

    #[test]
    fn fichiers_d_un_torrent() {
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
    fn garde_persistant() {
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

    /// De bout en bout : un « film » qui contient un .exe est mis en pause
    /// une seule fois, l'alerte est visible dans la liste, « Voir les
    /// fichiers » le signale, et une reprise par l'utilisateur tient même
    /// après un redémarrage.
    #[test]
    fn film_avec_exe_mis_en_pause_une_fois() {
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
        // Lent exprès : le garde doit passer avant la fin du téléchargement.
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
            assert!(started.elapsed() < Duration::from_secs(30), "trop long");
            std::thread::sleep(Duration::from_millis(200));
        };
        assert!(alert.unexpected && alert.auto_paused);
        assert_eq!(alert.found.total, 1);
        assert!(alert.found.names[0].ends_with("Codec-setup.exe"));
        assert_eq!(other.list()[0].state, "pause");

        // « Voir les fichiers » : métadonnées déjà dans le moteur.
        match other.torrent_contents(&magnet) {
            Contents::Pret { files, found, .. } => {
                assert_eq!(files, 2);
                assert_eq!(found.total, 1);
            }
            c => panic!("{c:?}"),
        }

        // L'utilisateur reprend : le garde n'y touche plus, même relancé.
        other.resume(&hash).unwrap();
        *other.exe_guard().lock().unwrap() = Guard::load(guard_file(&torrents));
        check(&other, true, film);
        assert_ne!(other.list()[0].state, "pause");

        // Un logiciel avec un .exe : pas d'alerte rouge, pas de pause.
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
