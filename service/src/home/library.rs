//! Rangement des téléchargements terminés façon Plex / Jellyfin / Kodi
//! (Réglages › Téléchargements). Chaque téléchargement fini reçoit une
//! place lisible par un serveur multimédia, dans un dossier racine :
//! « Vidéos/Films/Dune (2021)/Dune (2021).mkv »,
//! « Vidéos/Séries/Pioneer One/Saison 1/Pioneer One - S01E03.mkv »…
//!
//! Les fichiers ne sont ni copiés ni déplacés : ce sont des liens physiques
//! (même contenu sur le disque, aucune place en plus), si bien que le
//! torrent continue d'être partagé depuis son dossier d'origine. Un lien
//! physique exige le même disque : sinon, rien n'est fait et l'interface
//! le dit. Après le rangement, Jellyfin ou Plex peut être prévenu (adresse
//! et clé gardées dans `rangement.json`, sur ce PC seulement).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use crate::release_name;

/// Groupes rangés, et leur modèle de dossier par défaut.
pub const GROUPS: [&str; 5] = ["films", "series", "musique", "livres", "programmes"];

fn default_template(model: &str, group: &str) -> &'static str {
    match (model, group) {
        ("kodi", "series") => "Vidéos/Séries/{Série}/Season {S}",
        (_, "films") => "Vidéos/Films/{Titre} ({Année})",
        (_, "series") => "Vidéos/Séries/{Série}/Saison {S}",
        (_, "musique") => "Musique/{Artiste}/{Album} ({Année})",
        (_, "livres") => "Livres/{Auteur}",
        _ => "Programmes/{Titre}",
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MediaServer {
    pub enabled: bool,
    /// « jellyfin » (Emby aussi) ou « plex ».
    pub kind: String,
    /// Adresse du serveur, par exemple « http://192.168.1.20:8096 ».
    pub url: String,
    /// Clé d'API (Jellyfin) ou jeton (Plex). Jamais renvoyée à l'interface.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub token: String,
}

impl Default for MediaServer {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: "jellyfin".into(),
            url: String::new(),
            token: String::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Config {
    pub enabled: bool,
    /// « plex » (vaut aussi pour Jellyfin et Emby), « kodi » ou « perso ».
    pub model: String,
    /// Dossier racine ; vide : « Médiathèque » dans le dossier de
    /// téléchargement (même disque, pour les liens physiques).
    pub root: String,
    /// Modèles du mode « perso », par groupe.
    pub templates: BTreeMap<String, String>,
    pub server: MediaServer,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            model: "plex".into(),
            root: String::new(),
            templates: BTreeMap::new(),
            server: MediaServer::default(),
        }
    }
}

impl Config {
    pub fn template(&self, group: &str) -> String {
        if self.model == "perso" {
            if let Some(t) = self.templates.get(group).filter(|t| !t.trim().is_empty()) {
                return t.clone();
            }
        }
        default_template(&self.model, group).to_owned()
    }

    pub fn root_dir(&self, download_dir: &Path) -> PathBuf {
        if self.root.trim().is_empty() {
            download_dir.join("Médiathèque")
        } else {
            PathBuf::from(self.root.trim())
        }
    }
}

/// Ce qu'on sait du téléchargement pour le ranger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Meta {
    /// Catégorie de la fiche (« film », « serie »…), ou devinée.
    pub category: String,
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub author: Option<String>,
}

impl Meta {
    /// D'après le seul nom du torrent (sans fiche au catalogue).
    pub fn from_name(name: &str) -> Self {
        let r = release_name::parse(name);
        Self {
            category: if r.series {
                "serie".into()
            } else if r.not_video {
                "autre".into()
            } else {
                "film".into()
            },
            title: if r.title.is_empty() {
                name.to_owned()
            } else {
                r.title
            },
            year: r.year,
            season: r.season,
            episode: r.episode,
            ..Self::default()
        }
    }
}

fn group_of(category: &str) -> Option<&'static str> {
    match category {
        "film" => Some("films"),
        "serie" => Some("series"),
        "musique" => Some("musique"),
        "livre" => Some("livres"),
        "jeu" | "logiciel" => Some("programmes"),
        _ => None,
    }
}

/// Nom de fichier ou de dossier sans caractère interdit (Windows compris).
pub fn clean(part: &str) -> String {
    let s: String = part
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let s = s.trim_matches(|c: char| c == '.' || c == ' ');
    let s: String = s.chars().take(120).collect();
    let reserved = ["con", "prn", "aux", "nul", "com1", "lpt1"];
    if s.is_empty() || reserved.contains(&s.to_lowercase().as_str()) {
        "Sans titre".into()
    } else {
        s
    }
}

/// Dossier relatif d'après le modèle, chaque morceau nettoyé.
pub fn folder(template: &str, m: &Meta) -> PathBuf {
    let unknown = |v: &Option<String>| v.clone().filter(|s| !s.trim().is_empty());
    let mut out = PathBuf::new();
    for part in template.split(['/', '\\']).filter(|p| !p.trim().is_empty()) {
        let mut s = part
            .replace("{Titre}", &m.title)
            .replace("{Série}", &m.title)
            .replace("{S}", &m.season.unwrap_or(1).to_string())
            .replace(
                "{Artiste}",
                &unknown(&m.artist).unwrap_or_else(|| "Artiste inconnu".into()),
            )
            .replace(
                "{Album}",
                &unknown(&m.album).unwrap_or_else(|| m.title.clone()),
            )
            .replace(
                "{Auteur}",
                &unknown(&m.author).unwrap_or_else(|| "Auteur inconnu".into()),
            );
        s = match m.year {
            Some(y) => s.replace("{Année}", &y.to_string()),
            // « Dune ({Année}) » sans année : « Dune ».
            None => s.replace(" ({Année})", "").replace("{Année}", ""),
        };
        out.push(clean(&s));
    }
    out
}

const VIDEO: [&str; 8] = ["mkv", "mp4", "avi", "m4v", "mov", "wmv", "ts", "webm"];
const SUBS: [&str; 4] = ["srt", "ass", "ssa", "vtt"];

fn ext(path: &str) -> String {
    Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

/// Suffixe de langue d'un sous-titre : « film.fr.srt » → « .fr ».
fn lang_suffix(path: &str) -> String {
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    match stem.rsplit_once('.') {
        Some((_, l))
            if (2..=3).contains(&l.len()) && l.chars().all(|c| c.is_ascii_alphabetic()) =>
        {
            format!(".{}", l.to_ascii_lowercase())
        }
        _ => String::new(),
    }
}

/// Chemin relatif sûr (aucun « .. », rien d'absolu), morceaux nettoyés.
fn safe_rel(path: &str) -> PathBuf {
    Path::new(path)
        .components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(clean(&p.to_string_lossy())),
            _ => None,
        })
        .collect()
}

/// Où va chaque fichier : (chemin dans le torrent, chemin relatif à la
/// racine). Vide si la catégorie ne se range pas.
pub fn plan(config: &Config, m: &Meta, files: &[(String, u64)]) -> Vec<(String, PathBuf)> {
    let Some(group) = group_of(&m.category) else {
        return Vec::new();
    };
    let dir = folder(&config.template(group), m);
    let videos: Vec<&(String, u64)> = files
        .iter()
        .filter(|(p, _)| VIDEO.contains(&ext(p).as_str()))
        .collect();
    // Vidéo principale : la plus grosse (les « sample » restent à part).
    let main = videos
        .iter()
        .max_by_key(|(_, size)| *size)
        .map(|(p, _)| p.clone());
    let base = match group {
        "films" => Some(clean(&match m.year {
            Some(y) => format!("{} ({y})", m.title),
            None => m.title.clone(),
        })),
        _ => None,
    };
    let episode_name = |p: &str| -> Option<String> {
        let r = release_name::parse(Path::new(p).file_name()?.to_str()?);
        let (s, e) = (r.season.or(m.season)?, r.episode.or(m.episode)?);
        Some(clean(&format!("{} - S{s:02}E{e:02}", m.title)))
    };
    files
        .iter()
        .map(|(p, _)| {
            let e = ext(p);
            let name = match group {
                "films" if main.as_deref() == Some(p.as_str()) => {
                    base.clone().map(|b| format!("{b}.{e}"))
                }
                "films" if SUBS.contains(&e.as_str()) => {
                    base.clone().map(|b| format!("{b}{}.{e}", lang_suffix(p)))
                }
                "series" if VIDEO.contains(&e.as_str()) && videos.len() <= 60 => {
                    episode_name(p).map(|n| format!("{n}.{e}"))
                }
                "series" if SUBS.contains(&e.as_str()) => {
                    episode_name(p).map(|n| format!("{n}{}.{e}", lang_suffix(p)))
                }
                _ => None,
            };
            let rel = match name {
                Some(n) => dir.join(clean(&n)),
                // Le reste garde sa place dans le torrent (sans le dossier
                // de tête, qui porte le nom du torrent).
                None => {
                    let inner = safe_rel(p);
                    let mut parts = inner.components();
                    let stripped: PathBuf = if files.len() > 1 && inner.components().count() > 1 {
                        parts.next();
                        parts.collect()
                    } else {
                        inner
                    };
                    dir.join(stripped)
                }
            };
            (p.clone(), rel)
        })
        .collect()
}

/// Exemple affiché sous les réglages.
pub fn preview(config: &Config, m: &Meta, files: &[(String, u64)]) -> Vec<String> {
    plan(config, m, files)
        .into_iter()
        .map(|(_, rel)| rel.to_string_lossy().replace('\\', "/"))
        .collect()
}

/// Pour l'interface : le modèle de chaque groupe et un exemple de rangement.
#[derive(Debug, Serialize)]
pub struct Example {
    pub group: &'static str,
    pub template: String,
    pub source: String,
    pub result: Vec<String>,
}

pub fn examples(config: &Config) -> Vec<Example> {
    GROUPS
        .iter()
        .map(|&group| {
            let (source, meta, files): (&str, Meta, Vec<(String, u64)>) = match group {
                "films" => (
                    "Nosferatu.1922.1080p.BluRay.x264-GRP.mkv",
                    Meta {
                        category: "film".into(),
                        title: "Nosferatu".into(),
                        year: Some(1922),
                        ..Meta::default()
                    },
                    vec![("Nosferatu.1922.1080p.BluRay.x264-GRP.mkv".into(), 2)],
                ),
                "series" => (
                    "Pioneer.One.S01E03.720p.WEB.x264-GRP.mkv",
                    Meta {
                        category: "serie".into(),
                        title: "Pioneer One".into(),
                        season: Some(1),
                        episode: Some(3),
                        ..Meta::default()
                    },
                    vec![
                        ("Pioneer.One.S01E03.720p.WEB.x264-GRP.mkv".into(), 2),
                        ("Pioneer.One.S01E03.720p.WEB.x264-GRP.fr.srt".into(), 1),
                    ],
                ),
                "musique" => (
                    "Nine Inch Nails - Ghosts I-IV (2008) [FLAC]",
                    Meta {
                        category: "musique".into(),
                        title: "Ghosts I-IV".into(),
                        year: Some(2008),
                        artist: Some("Nine Inch Nails".into()),
                        album: Some("Ghosts I-IV".into()),
                        ..Meta::default()
                    },
                    vec![
                        ("Ghosts I-IV/01 - 1 Ghosts I.flac".into(), 1),
                        ("Ghosts I-IV/cover.jpg".into(), 1),
                    ],
                ),
                "livres" => (
                    "Victor Hugo - Les Misérables.epub",
                    Meta {
                        category: "livre".into(),
                        title: "Les Misérables".into(),
                        author: Some("Victor Hugo".into()),
                        ..Meta::default()
                    },
                    vec![("Victor Hugo - Les Misérables.epub".into(), 1)],
                ),
                _ => (
                    "Blender-4.3-linux-x64",
                    Meta {
                        category: "logiciel".into(),
                        title: "Blender 4.3".into(),
                        ..Meta::default()
                    },
                    vec![
                        ("Blender-4.3-linux-x64/blender".into(), 1),
                        ("Blender-4.3-linux-x64/README.txt".into(), 1),
                    ],
                ),
            };
            Example {
                group,
                template: config.template(group),
                source: source.into(),
                result: preview(config, &meta, &files),
            }
        })
        .collect()
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Done {
    /// Torrents déjà rangés.
    hashes: BTreeMap<String, u64>,
}

pub struct Library {
    config: Mutex<Config>,
    done: Mutex<Done>,
    file: Option<PathBuf>,
    done_file: Option<PathBuf>,
}

/// Résultat d'un rangement.
#[derive(Debug, Default, Serialize)]
pub struct Outcome {
    pub linked: u32,
    pub already: u32,
    /// Fichiers impossibles à lier (autre disque…), avec la raison.
    pub failed: Vec<String>,
}

fn read<T: for<'de> Deserialize<'de> + Default>(path: &Path) -> T {
    std::fs::read(path)
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

impl Library {
    pub fn open(file: PathBuf, done_file: PathBuf) -> Self {
        Self {
            config: Mutex::new(read(&file)),
            done: Mutex::new(read(&done_file)),
            file: Some(file),
            done_file: Some(done_file),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            config: Mutex::default(),
            done: Mutex::default(),
            file: None,
            done_file: None,
        }
    }

    pub fn config(&self) -> Config {
        self.config
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Nouveaux réglages. Un jeton vide garde l'ancien (il n'est jamais
    /// renvoyé à l'interface).
    pub fn set_config(&self, mut new: Config) -> Result<(), String> {
        if !["plex", "kodi", "perso"].contains(&new.model.as_str()) {
            return Err("Modèle inconnu.".into());
        }
        if !["jellyfin", "plex"].contains(&new.server.kind.as_str()) {
            return Err("Serveur multimédia inconnu.".into());
        }
        let url = new.server.url.trim().trim_end_matches('/').to_owned();
        if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("L'adresse du serveur commence par http:// ou https://.".into());
        }
        new.server.url = url.chars().take(300).collect();
        if new.root.chars().count() > 1000 || new.root.chars().any(char::is_control) {
            return Err("Dossier racine invalide.".into());
        }
        if !new.root.trim().is_empty() && !Path::new(new.root.trim()).is_absolute() {
            return Err(
                "Indiquez un dossier racine complet (par exemple /home/moi/Médiathèque).".into(),
            );
        }
        new.templates.retain(|k, v| {
            *v = v.chars().filter(|c| !c.is_control()).take(200).collect();
            GROUPS.contains(&k.as_str())
        });
        let mut config = self.config.lock().unwrap_or_else(|e| e.into_inner());
        if new.server.token.is_empty() {
            new.server.token = config.server.token.clone();
        }
        new.server.token = new.server.token.trim().chars().take(200).collect();
        *config = new;
        if let Some(file) = &self.file {
            let json = serde_json::to_vec(&*config).map_err(|e| e.to_string())?;
            fsutil::write_private(file, &json).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    pub fn is_done(&self, hash: &str) -> bool {
        self.done
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .hashes
            .contains_key(hash)
    }

    fn mark_done(&self, hash: &str, now: u64) {
        let mut done = self.done.lock().unwrap_or_else(|e| e.into_inner());
        done.hashes.insert(hash.to_owned(), now);
        if let Some(file) = &self.done_file {
            if let Ok(json) = serde_json::to_vec(&*done) {
                let _ = fsutil::write_private(file, &json);
            }
        }
    }

    /// Range un téléchargement : `folder` est son dossier sur le disque,
    /// `files` ses fichiers (chemin dans le torrent, taille).
    pub fn organize(
        &self,
        hash: &str,
        folder: &Path,
        files: &[(String, u64)],
        meta: &Meta,
        download_dir: &Path,
        now: u64,
    ) -> Outcome {
        let config = self.config();
        let root = config.root_dir(download_dir);
        let mut out = Outcome::default();
        for (src_rel, dst_rel) in plan(&config, meta, files) {
            let src = folder.join(safe_rel(&src_rel));
            let dst = root.join(&dst_rel);
            if dst.exists() {
                out.already += 1;
                continue;
            }
            let made = dst
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::hard_link(&src, &dst));
            match made {
                Ok(()) => out.linked += 1,
                Err(e) => out.failed.push(format!("{} : {e}", dst_rel.display())),
            }
        }
        if out.failed.is_empty() {
            self.mark_done(hash, now);
        }
        out
    }

    /// Prévient Jellyfin ou Plex qu'il y a du nouveau.
    pub async fn refresh_server(&self) -> anyhow::Result<()> {
        let s = self.config().server;
        anyhow::ensure!(
            !s.url.is_empty() && !s.token.is_empty(),
            "Adresse ou clé manquante."
        );
        let client = reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(10))
            .user_agent(concat!("VeldraMesh/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let status = if s.kind == "plex" {
            client
                .get(format!("{}/library/sections/all/refresh", s.url))
                .header("X-Plex-Token", &s.token)
                .send()
                .await?
                .status()
        } else {
            client
                .post(format!("{}/Library/Refresh", s.url))
                .header("X-Emby-Token", &s.token)
                .send()
                .await?
                .status()
        };
        anyhow::ensure!(status.is_success(), "Le serveur a répondu {status}.");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, u64)]) -> Vec<(String, u64)> {
        list.iter().map(|(p, s)| ((*p).to_owned(), *s)).collect()
    }

    fn rels(plan: Vec<(String, PathBuf)>) -> Vec<String> {
        plan.into_iter()
            .map(|(_, r)| r.to_string_lossy().replace('\\', "/"))
            .collect()
    }

    #[test]
    fn range_un_film_et_ses_sous_titres() {
        let m = Meta {
            category: "film".into(),
            title: "Dune: Part Two".into(),
            year: Some(2024),
            ..Meta::default()
        };
        let f = files(&[
            ("Dune.2024.1080p/Dune.2024.1080p.mkv", 5000),
            ("Dune.2024.1080p/Sample/sample.mkv", 10),
            ("Dune.2024.1080p/Dune.2024.1080p.fr.srt", 1),
        ]);
        assert_eq!(
            rels(plan(&Config::default(), &m, &f)),
            [
                "Vidéos/Films/Dune Part Two (2024)/Dune Part Two (2024).mkv",
                "Vidéos/Films/Dune Part Two (2024)/Sample/sample.mkv",
                "Vidéos/Films/Dune Part Two (2024)/Dune Part Two (2024).fr.srt",
            ]
        );
    }

    #[test]
    fn range_une_saison() {
        let m = Meta::from_name("Pioneer.One.S01.720p.WEB.x264-GRP");
        assert_eq!(m.category, "serie");
        let f = files(&[
            ("Pioneer.One.S01/Pioneer.One.S01E03.720p.mkv", 500),
            ("Pioneer.One.S01/Pioneer.One.S01E03.720p.fr.srt", 1),
        ]);
        let mut kodi = Config::default();
        kodi.model = "kodi".into();
        assert_eq!(
            rels(plan(&kodi, &m, &f)),
            [
                "Vidéos/Séries/Pioneer One/Season 1/Pioneer One - S01E03.mkv",
                "Vidéos/Séries/Pioneer One/Season 1/Pioneer One - S01E03.fr.srt",
            ]
        );
    }

    #[test]
    fn aucun_chemin_ne_sort_de_la_racine() {
        let mut c = Config::default();
        c.model = "perso".into();
        c.templates
            .insert("programmes".into(), "../../{Titre}/..".into());
        let m = Meta {
            category: "logiciel".into(),
            title: "../etc".into(),
            ..Meta::default()
        };
        for r in rels(plan(&c, &m, &files(&[("../../x/../y.exe", 1)]))) {
            assert!(!r.split('/').any(|p| p == ".." || p == "."), "{r}");
        }
        assert!(plan(
            &c,
            &Meta {
                category: "autre".into(),
                ..m
            },
            &files(&[("a", 1)])
        )
        .is_empty());
    }

    #[test]
    fn cree_des_liens_physiques() {
        let dir = std::env::temp_dir().join(format!("veldra-rangement-{}", std::process::id()));
        let dl = dir.join("dl");
        std::fs::create_dir_all(dl.join("Film")).unwrap();
        std::fs::write(dl.join("Film/film.mkv"), b"abc").unwrap();
        let lib = Library::in_memory();
        let m = Meta {
            category: "film".into(),
            title: "Film".into(),
            year: Some(2000),
            ..Meta::default()
        };
        let out = lib.organize("h", &dl, &files(&[("Film/film.mkv", 3)]), &m, &dl, 1);
        assert_eq!(out.linked, 1, "{:?}", out.failed);
        let made = dl.join("Médiathèque/Vidéos/Films/Film (2000)/Film (2000).mkv");
        assert_eq!(std::fs::read(&made).unwrap(), b"abc");
        assert!(lib.is_done("h"));
        let again = lib.organize("h", &dl, &files(&[("Film/film.mkv", 3)]), &m, &dl, 2);
        assert_eq!(again.already, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
