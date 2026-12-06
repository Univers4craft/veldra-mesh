//! Création du torrent d'un dossier partagé, en suivant l'avancement.
//!
//! Le calcul des empreintes lit tout le contenu, ce qui prend plusieurs
//! minutes pour un gros dossier : le nombre d'octets déjà lus est publié au
//! fur et à mesure pour la barre de progression de Mes partages.

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::Context;

/// Taille des morceaux : celle que choisit librqbit, pour garder les mêmes
/// empreintes qu'avant, jusqu'à `MAX_PIECES` morceaux.
const PIECE_LENGTH: usize = 2 * 1024 * 1024;
/// Au-delà (16 Go en morceaux de 2 Mo), les morceaux grossissent : un
/// dossier de plusieurs To donnerait sinon un .torrent de dizaines de Mo.
const MAX_PIECES: u64 = 8_192;
const MAX_PIECE_LENGTH: usize = 16 * 1024 * 1024;

/// Taille des morceaux d'un contenu de `total` octets.
fn piece_length(total: u64) -> usize {
    let mut len = PIECE_LENGTH;
    while len < MAX_PIECE_LENGTH && total.div_ceil(len as u64) > MAX_PIECES {
        len *= 2;
    }
    len
}

/// Avancement d'une préparation, lu par l'API pendant le calcul.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub total: AtomicU64,
}

impl Progress {
    pub fn get(&self) -> (u64, u64) {
        (
            self.done.load(Ordering::Relaxed),
            self.total.load(Ordering::Relaxed),
        )
    }
}

pub struct Created {
    /// Fichier .torrent complet (bencode).
    pub torrent: Vec<u8>,
    pub info_hash: [u8; 20],
    pub total_bytes: u64,
    /// Dossier où se trouvent les fichiers pour le moteur.
    pub output_folder: PathBuf,
}

/// Lit `path` (dossier ou fichier) et construit son torrent. Bloquant.
pub fn create(path: &Path, progress: &Progress) -> anyhow::Result<Created> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .with_context(|| format!("nom illisible : {path:?}"))?
        .to_owned();
    let single = !path.is_dir();
    let mut files: Vec<(PathBuf, Vec<String>, u64)> = Vec::new();
    if single {
        let len = path.metadata().with_context(|| format!("{path:?}"))?.len();
        files.push((path.to_owned(), Vec::new(), len));
    } else {
        for entry in walkdir::WalkDir::new(path).sort_by_file_name() {
            let entry = entry.with_context(|| format!("lecture de {path:?}"))?;
            if !entry.file_type().is_file() {
                continue;
            }
            let rel = entry.path().strip_prefix(path)?;
            let parts = rel
                .components()
                .map(|c| c.as_os_str().to_str().map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .with_context(|| format!("nom illisible : {rel:?}"))?;
            let len = entry.metadata()?.len();
            files.push((entry.into_path(), parts, len));
        }
    }
    let total: u64 = files.iter().map(|f| f.2).sum();
    if total == 0 {
        anyhow::bail!("le dossier est vide");
    }
    progress.total.store(total, Ordering::Relaxed);
    progress.done.store(0, Ordering::Relaxed);
    let piece = piece_length(total);

    let mut pieces = Vec::new();
    let mut hasher = sha1_smol::Sha1::new();
    let mut in_piece = 0usize;
    let mut buf = vec![0u8; 1 << 20];
    let mut done = 0u64;
    for (file, _, _) in &files {
        let mut fd = File::open(file).with_context(|| format!("ouverture de {file:?}"))?;
        loop {
            let want = (piece - in_piece).min(buf.len());
            let n = fd
                .read(&mut buf[..want])
                .with_context(|| format!("lecture de {file:?}"))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
            in_piece += n;
            done += n as u64;
            progress.done.store(done, Ordering::Relaxed);
            if in_piece == piece {
                pieces.extend_from_slice(&hasher.digest().bytes());
                hasher.reset();
                in_piece = 0;
            }
        }
    }
    if in_piece > 0 {
        pieces.extend_from_slice(&hasher.digest().bytes());
    }
    if done != total {
        anyhow::bail!("le contenu a changé pendant la lecture, réessayez");
    }

    let info = info_dict(&name, single.then_some(total), piece, &files, &pieces);
    let info_hash = sha1_smol::Sha1::from(&info).digest().bytes();
    let mut torrent = b"d4:info".to_vec();
    torrent.extend_from_slice(&info);
    torrent.push(b'e');
    let output_folder = if single {
        path.canonicalize()?
            .parent()
            .context("fichier sans dossier parent")?
            .to_path_buf()
    } else {
        path.to_owned()
    };
    Ok(Created {
        torrent,
        info_hash,
        total_bytes: total,
        output_folder,
    })
}

/// Dictionnaire `info` en bencode, clés dans l'ordre exigé.
fn info_dict(
    name: &str,
    single_length: Option<u64>,
    piece_length: usize,
    files: &[(PathBuf, Vec<String>, u64)],
    pieces: &[u8],
) -> Vec<u8> {
    let mut out = b"d".to_vec();
    match single_length {
        Some(len) => {
            bytes(&mut out, b"length");
            int(&mut out, len);
        }
        None => {
            bytes(&mut out, b"files");
            out.push(b'l');
            for (_, parts, len) in files {
                out.push(b'd');
                bytes(&mut out, b"length");
                int(&mut out, *len);
                bytes(&mut out, b"path");
                out.push(b'l');
                for p in parts {
                    bytes(&mut out, p.as_bytes());
                }
                out.extend_from_slice(b"ee");
            }
            out.push(b'e');
        }
    }
    bytes(&mut out, b"name");
    bytes(&mut out, name.as_bytes());
    bytes(&mut out, b"piece length");
    int(&mut out, piece_length as u64);
    bytes(&mut out, b"pieces");
    bytes(&mut out, pieces);
    out.push(b'e');
    out
}

fn bytes(out: &mut Vec<u8>, b: &[u8]) {
    out.extend_from_slice(format!("{}:", b.len()).as_bytes());
    out.extend_from_slice(b);
}

fn int(out: &mut Vec<u8>, n: u64) {
    out.extend_from_slice(format!("i{n}e").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn morceaux_plus_gros_pour_un_tres_gros_contenu() {
        const GO: u64 = 1024 * 1024 * 1024;
        // Jusqu'à 16 Go : mêmes empreintes qu'avant.
        assert_eq!(piece_length(7 * GO), PIECE_LENGTH);
        assert_eq!(piece_length(16 * GO), PIECE_LENGTH);
        assert_eq!(piece_length(20 * GO), 4 * 1024 * 1024);
        assert_eq!(piece_length(100 * GO), MAX_PIECE_LENGTH);
        assert_eq!(piece_length(4096 * GO), MAX_PIECE_LENGTH);
    }

    #[test]
    fn torrent_d_un_dossier() {
        let dir = std::env::temp_dir().join(format!("veldra-mk-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("sous")).unwrap();
        std::fs::write(dir.join("a.txt"), vec![1u8; PIECE_LENGTH + 10]).unwrap();
        std::fs::write(dir.join("sous/b.txt"), b"bonjour").unwrap();
        let progress = Progress::default();
        let created = create(&dir, &progress).unwrap();
        assert_eq!(progress.get(), (created.total_bytes, created.total_bytes));
        assert_eq!(created.total_bytes, PIECE_LENGTH as u64 + 17);
        let meta = librqbit::torrent_from_bytes(&created.torrent).unwrap();
        assert_eq!(meta.info_hash.0, created.info_hash);
        assert_eq!(meta.info.data.pieces.as_ref().len(), 40);
        let files = meta.info.data.files.unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[1].length, 7);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
