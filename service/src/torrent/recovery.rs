//! Reprise après un arrêt brutal (coupure de courant, plantage, PC éteint
//! de force).
//!
//! Le moteur garde la liste des torrents dans `session.json`, un fichier
//! `<empreinte>.torrent` et l'état des morceaux reçus (`<empreinte>.bitv`)
//! par téléchargement. Il sait déjà refaire une vérification complète quand
//! un `.bitv` est faux ou tronqué, mais un `session.json` illisible
//! l'empêche de démarrer du tout : le service ne se lançait plus.
//!
//! Avant le démarrage, on écarte donc un `session.json` illisible et les
//! restes d'écritures interrompues ; après, on reconstruit la liste à partir
//! des `.torrent` (le moteur revérifie entièrement les fichiers partiels déjà
//! sur le disque et ne retélécharge que ce qui manque ou est abîmé), ou l'on
//! range les restes de téléchargements retirés.
//!
//! Un téléchargement de `session.json` dont le `.torrent` a disparu (ou est
//! vide) est relancé par le moteur comme un lien magnet, et l'ouverture de
//! la session attend ses métadonnées sans fin : veldrad restait figé à
//! « ouverture de la session ». Ces entrées sont donc retirées de
//! `session.json` avant le démarrage et rangées dans `sans-fichier-torrent.json`
//! (les fichiers déjà téléchargés ne sont pas touchés). Une fois le service
//! lancé, chacune est recherchée en arrière-plan comme un lien magnet, sans
//! rien bloquer ; elle quitte ce fichier quand elle est retrouvée ou que
//! l'utilisateur l'annule.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet, Session};
use serde_json::Value;

use super::{parse_hash, Engine, Pending};

const SESSION: &str = "session.json";
/// Téléchargements retirés de `session.json` faute de `.torrent`.
const ASIDE: &str = "sans-fichier-torrent.json";

/// Sérialise les écritures de `sans-fichier-torrent.json`.
static ASIDE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Prepared {
    /// La liste des torrents est à reconstruire après le démarrage.
    pub rebuild: bool,
    /// Téléchargements sans `.torrent`, à rechercher en arrière-plan.
    pub aside: Vec<Aside>,
}

/// Téléchargement mis de côté, tel que `session.json` le décrivait.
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

/// À appeler avant d'ouvrir la session du moteur.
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
            eprintln!("liste des torrents illisible : reconstruite à partir des .torrent");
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

/// `.torrent` présent et non vide pour cette empreinte.
fn has_torrent_file(dir: &Path, hash: &str) -> bool {
    std::fs::metadata(dir.join(format!("{hash}.torrent"))).is_ok_and(|m| m.len() > 0)
}

/// Retire de `session.json` les téléchargements sans `.torrent` et les range
/// dans `sans-fichier-torrent.json`. Renvoie tous les téléchargements mis de
/// côté, y compris ceux des démarrages précédents.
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
        // Copie de la liste d'origine, au cas où.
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
                        "téléchargement {hash} (n° {id}) sans fichier .torrent : mis de côté \
                         pour ne pas bloquer le démarrage, recherché en arrière-plan \
                         (les fichiers déjà reçus sont gardés)"
                    );
                }
            }
            Err(e) => {
                eprintln!("mise de côté des téléchargements sans .torrent impossible : {e:#}")
            }
        }
    }
    stored
        .iter()
        .map(|(hash, entry)| Aside::from_entry(hash, entry))
        .collect()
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

/// Le téléchargement n'a plus à être recherché (retrouvé ou annulé).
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
        eprintln!("liste des téléchargements mis de côté non mise à jour : {e:#}");
    }
}

fn write_atomic(file: &Path, value: &Value) -> anyhow::Result<()> {
    let tmp = file.with_extension("json.ecriture");
    std::fs::write(&tmp, serde_json::to_vec(value)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

/// Recherche en arrière-plan, comme un lien magnet, des téléchargements mis
/// de côté. Ils apparaissent dans la liste en « Récupération des
/// informations… » et peuvent être annulés comme un magnet ordinaire.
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
                    relaunch: (!item.paused).then(|| super::entraide::Relaunch {
                        output_folder: item.output_folder.clone(),
                        only_files: item.only_files.clone(),
                    }),
                },
            );
        // Le .torrent est peut-être revenu, ou dans un dossier de
        // l'utilisateur : les métadonnées sont alors tout de suite là.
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
            // Les fichiers déjà reçus sont vérifiés et repris.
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
            // Annulé pendant la recherche (la liste est déjà à jour, voir
            // `Engine::remove`) : on retire ce qui vient d'arriver.
            if cancelled {
                let _ = session.delete(TorrentIdOrHash::Hash(id), false).await;
            } else {
                forget_aside(&dir, &item.hash);
                eprintln!("téléchargement {} retrouvé", item.hash);
            }
        });
    }
}

/// À appeler une fois la session ouverte. `keep` : empreintes à ne jamais
/// toucher (Mes partages, recréés à part). Renvoie le nombre de
/// téléchargements récupérés.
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
            // Reste d'un téléchargement retiré pendant un arrêt brutal.
            let _ = std::fs::remove_file(&file);
            let _ = std::fs::remove_file(dir.join(format!("{hash}.bitv")));
            continue;
        }
        let Ok(bytes) = std::fs::read(&file) else {
            continue;
        };
        // L'état des morceaux date peut-être d'avant la coupure, et le
        // moteur ne le contrôle que par sondage : vérification complète.
        let _ = std::fs::remove_file(dir.join(format!("{hash}.bitv")));
        let opts = AddTorrentOptions {
            output_folder: Some(download_dir.to_string_lossy().into_owned()),
            // Les fichiers partiels existent déjà : on les reprend.
            overwrite: true,
            ..Default::default()
        };
        match session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(opts))
            .await
        {
            Ok(_) => recovered += 1,
            Err(e) => eprintln!("téléchargement {hash} non récupéré : {e:#}"),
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

/// Fichiers temporaires laissés par une écriture interrompue.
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

/// Fichiers `<empreinte de 40 caractères hexadécimaux>.<ext>` du dossier.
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

    #[test]
    fn session_illisible_mise_de_cote() {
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
    fn session_saine_gardee() {
        let dir = scratch("saine");
        std::fs::write(dir.join(SESSION), b"{\"torrents\":{}}").unwrap();
        assert!(!prepare(&dir).rebuild);
        assert!(dir.join(SESSION).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn session_absente_avec_torrents() {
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
    fn entree_sans_torrent_mise_de_cote() {
        let dir = scratch("sans-torrent");
        std::fs::write(dir.join(format!("{HASH}.torrent")), b"d4:infod").unwrap();
        // .torrent vide : le moteur le prendrait aussi pour un lien magnet.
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

        // Démarrage suivant : rien à retirer, mais toujours à rechercher.
        assert_eq!(prepare(&dir).aside.len(), 1);
        forget_aside(&dir, OTHER);
        assert!(!dir.join(ASIDE).exists());
        assert!(prepare(&dir).aside.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn session_complete_intacte() {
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
