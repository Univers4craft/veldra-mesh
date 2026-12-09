//! .torrent déjà présents chez l'utilisateur (sources « dossier de
//! .torrent »), par empreinte.
//!
//! Un lien magnet seul oblige à demander les métadonnées à un pair
//! joignable, ce qui peut ne jamais aboutir. Quand le .torrent est sur le
//! disque, le téléchargement part de lui et ne cherche plus que les données.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use veldra_core::paths;

/// Sérialise les écritures (plusieurs dossiers peuvent être relus en même
/// temps).
static LOCK: Mutex<()> = Mutex::new(());

fn index_file() -> PathBuf {
    paths::data_dir().join("dossier-torrents.json")
}

fn load(file: &Path) -> BTreeMap<String, PathBuf> {
    std::fs::read(file)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

/// Retient l'emplacement de ces .torrent (empreinte → fichier).
pub fn remember(entries: impl IntoIterator<Item = (String, PathBuf)>) -> anyhow::Result<()> {
    remember_in(&index_file(), entries)
}

fn remember_in(
    file: &Path,
    entries: impl IntoIterator<Item = (String, PathBuf)>,
) -> anyhow::Result<()> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut index = load(file);
    // Les fichiers disparus ne servent plus à rien.
    index.retain(|_, p| p.is_file());
    index.extend(entries.into_iter().map(|(h, p)| (h.to_lowercase(), p)));
    let tmp = file.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(&index)?)?;
    std::fs::rename(&tmp, file)?;
    Ok(())
}

/// Contenu du .torrent local de cette empreinte, s'il existe encore et
/// correspond bien.
pub fn torrent_bytes(hash: &str) -> Option<Vec<u8>> {
    bytes_in(&index_file(), hash)
}

fn bytes_in(file: &Path, hash: &str) -> Option<Vec<u8>> {
    let path = load(file).remove(&hash.to_lowercase())?;
    let bytes = std::fs::read(path).ok()?;
    let meta = librqbit::torrent_from_bytes(&bytes).ok()?;
    meta.info_hash
        .as_string()
        .eq_ignore_ascii_case(hash)
        .then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_torrent_by_fingerprint() {
        let root = std::env::temp_dir().join(format!("veldra-local-{}", std::process::id()));
        let data = root.join("Album");
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(data.join("piste.flac"), b"musique").unwrap();
        let created =
            crate::maketorrent::create(&data, &crate::maketorrent::Progress::default()).unwrap();
        let torrent = root.join("album.torrent");
        std::fs::write(&torrent, &created.torrent).unwrap();
        let hash = librqbit::torrent_from_bytes(&created.torrent)
            .unwrap()
            .info_hash
            .as_string();
        let index = root.join("index.json");
        remember_in(&index, [(hash.to_uppercase(), torrent.clone())]).unwrap();
        assert_eq!(bytes_in(&index, &hash), Some(created.torrent.clone()));
        // Un autre .torrent à cet endroit : refusé.
        std::fs::write(&torrent, b"d4:infod4:name1:x6:lengthi1eee").unwrap();
        assert_eq!(bytes_in(&index, &hash), None);
        std::fs::remove_file(&torrent).unwrap();
        remember_in(&index, []).unwrap();
        assert!(load(&index).is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
