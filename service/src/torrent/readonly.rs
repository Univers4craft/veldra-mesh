//! Read-only storage for the torrents of My shares.
//!
//! The engine usually opens each file read-write (and creates it
//! if missing). For a share, the app never has to write: we open read-only,
//! which also works on files that do not belong to the
//! user (Jellyfin library, network share...) and can neither
//! create nor damage a file.
//!
//! The session's default storage chooses according to the fingerprint: known share
//! → read-only in its folder, otherwise normal storage
//! (downloads). Shares are registered before the session
//! reloads its torrents at startup.

use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use librqbit::dht::Id20;
use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};

/// Output folder of each share, by fingerprint.
pub type ShareFolders = Arc<RwLock<HashMap<Id20, PathBuf>>>;

#[derive(Clone)]
pub struct Factory {
    pub shares: ShareFolders,
}

impl StorageFactory for Factory {
    type Storage = Box<dyn TorrentStorage>;

    fn create(
        &self,
        shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<Self::Storage> {
        let folder = self
            .shares
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&shared.info_hash)
            .cloned();
        Ok(match folder {
            Some(folder) => Box::new(ReadOnly {
                folder,
                files: Vec::new(),
            }),
            None => Box::new(FilesystemStorageFactory::default().create(shared, metadata)?),
        })
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }

    /// The engine's session backup only accepts normal on-disk
    /// storage; ours is one (same files, same folders),
    /// and it is the one that will serve for the reload at startup.
    fn is_type_id(&self, type_id: std::any::TypeId) -> bool {
        type_id == std::any::TypeId::of::<FilesystemStorageFactory>()
            || type_id == std::any::TypeId::of::<Self>()
    }
}

struct ReadOnly {
    folder: PathBuf,
    /// `None`: filler file (only zeros, absent from disk).
    files: Vec<Option<Arc<File>>>,
}

impl ReadOnly {
    fn file(&self, id: usize) -> anyhow::Result<Option<&Arc<File>>> {
        self.files
            .get(id)
            .map(Option::as_ref)
            .ok_or_else(|| anyhow::anyhow!("fichier {id} inconnu"))
    }
}

impl TorrentStorage for ReadOnly {
    fn init(
        &mut self,
        _shared: &ManagedTorrentShared,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<()> {
        let mut files = Vec::new();
        for info in metadata.file_infos.iter() {
            if info.attrs.padding {
                files.push(None);
                continue;
            }
            let path = self.folder.join(&info.relative_filename);
            let file = File::open(&path)
                .map_err(|e| anyhow::anyhow!("lecture impossible de {path:?} : {e}"))?;
            files.push(Some(Arc::new(file)));
        }
        self.files = files;
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
        match self.file(file_id)? {
            Some(f) => read_at(f, offset, buf),
            None => {
                buf.fill(0);
                Ok(())
            }
        }
    }

    fn pwrite_all(&self, _file_id: usize, _offset: u64, _buf: &[u8]) -> anyhow::Result<()> {
        anyhow::bail!("partage en lecture seule : les fichiers ne correspondent pas au torrent")
    }

    fn remove_file(&self, _file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        anyhow::bail!("les fichiers d'un partage ne sont jamais supprimés")
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, file_id: usize, length: u64) -> anyhow::Result<()> {
        let Some(f) = self.file(file_id)? else {
            return Ok(());
        };
        let actual = f.metadata()?.len();
        anyhow::ensure!(
            actual == length,
            "taille différente : {actual} octets au lieu de {length}"
        );
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self {
            folder: self.folder.clone(),
            files: self.files.clone(),
        }))
    }
}

#[cfg(unix)]
fn read_at(f: &File, offset: u64, buf: &mut [u8]) -> anyhow::Result<()> {
    use std::os::unix::fs::FileExt;
    Ok(f.read_exact_at(buf, offset)?)
}

#[cfg(windows)]
fn read_at(f: &File, mut offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        let n = f.seek_read(buf, offset)?;
        anyhow::ensure!(n > 0, "fin de fichier inattendue");
        offset += n as u64;
        buf = &mut buf[n..];
    }
    Ok(())
}

/// Output folder of a share for the engine: the folder itself for
/// a multi-file torrent, the parent for a single file.
pub fn output_folder(path: &Path, multi_file: bool) -> Option<PathBuf> {
    if multi_file {
        Some(path.to_owned())
    } else {
        path.parent().map(Path::to_owned)
    }
}
