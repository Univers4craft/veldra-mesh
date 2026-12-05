//! Fichiers des mises à jour sur ce PC : la dernière fiche de version connue
//! (`version.json`) et les fichiers, rangés par empreinte SHA-256.

use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

use sha2::{Digest, Sha256};
use veldra_core::release::{is_sha256, Release, MAX_FILE_BYTES};

pub struct Store {
    dir: PathBuf,
}

impl Store {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(dir.join("fichiers"));
        Self { dir }
    }

    pub fn release(&self) -> Option<Release> {
        let raw = fs::read(self.dir.join("version.json")).ok()?;
        let release: Release = serde_json::from_slice(&raw).ok()?;
        release.verify().is_ok().then_some(release)
    }

    pub fn save_release(&self, release: &Release) -> std::io::Result<()> {
        let tmp = self.dir.join("version.json.tmp");
        fs::write(&tmp, serde_json::to_vec_pretty(release)?)?;
        fs::rename(tmp, self.dir.join("version.json"))
    }

    pub fn file(&self, sha256: &str) -> Option<PathBuf> {
        if !is_sha256(sha256) {
            return None;
        }
        let path = self.dir.join("fichiers").join(sha256);
        path.is_file().then_some(path)
    }

    /// Écrit un fichier reçu d'un pair, seulement s'il a l'empreinte et la
    /// taille attendues.
    pub fn receive(&self, sha256: &str, size: u64, mut source: impl Read) -> std::io::Result<()> {
        if !is_sha256(sha256) || size > MAX_FILE_BYTES {
            return Err(std::io::Error::other("fichier refusé"));
        }
        let tmp = self.dir.join("fichiers").join(format!("{sha256}.part"));
        let mut out = fs::File::create(&tmp)?;
        let mut hasher = Sha256::new();
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;
        loop {
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > size {
                let _ = fs::remove_file(&tmp);
                return Err(std::io::Error::other("fichier trop gros"));
            }
            hasher.update(&buf[..n]);
            out.write_all(&buf[..n])?;
        }
        out.sync_all()?;
        if total != size || hex::encode(hasher.finalize()) != sha256 {
            let _ = fs::remove_file(&tmp);
            return Err(std::io::Error::other("empreinte incorrecte"));
        }
        fs::rename(tmp, self.dir.join("fichiers").join(sha256))
    }

    /// Garde seulement les fichiers de la version connue (et les
    /// téléchargements en cours, `.part`).
    pub fn prune(&self, keep: &[String]) {
        let Ok(entries) = fs::read_dir(self.dir.join("fichiers")) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) && !name.ends_with(".part") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refuse_un_contenu_different() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(dir.path().to_path_buf());
        let good = veldra_core::release::sha256_hex(b"bonjour");
        assert!(store.receive(&good, 7, &b"bonsoir"[..]).is_err());
        assert!(store.file(&good).is_none());
        store.receive(&good, 7, &b"bonjour"[..]).unwrap();
        assert!(store.file(&good).is_some());
        assert!(store.file("../x").is_none());
    }
}
