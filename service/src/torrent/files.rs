//! Files of a download: list with progress, and reading of a
//! piece of a file, even not finished yet (the engine then brings in
//! the requested pieces first). Serves playback during the
//! download and the interface's built-in viewer.
//!
//! Only types that are safe to display are served (video, audio,
//! image, PDF, text); everything else is refused. Nothing is ever
//! executed or handed to a system program.

use std::io::SeekFrom;
use std::path::Path;
use std::time::Duration;

use anyhow::Context;
use librqbit::ManagedTorrent;
use serde::Serialize;
use tiny_http::{Header, Request, Response};
use tokio::io::{AsyncReadExt, AsyncSeekExt};

use super::Engine;

/// Bytes served at most per request: the player asks again for the rest.
pub const CHUNK: u64 = 2 * 1024 * 1024;
/// Maximum wait for the missing pieces before answering.
const WAIT: Duration = Duration::from_secs(40);

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub index: usize,
    /// Path in the torrent (folders included).
    pub path: String,
    pub size: u64,
    /// Bytes received and verified.
    pub have: u64,
    /// "video", "audio", "image", "pdf", "texte" or "autre".
    pub kind: &'static str,
}

/// Main file of a download: the biggest one.
#[derive(Debug, Clone, Serialize)]
pub struct MainFile {
    pub index: usize,
    pub kind: &'static str,
    /// Received in full.
    pub ready: bool,
    /// The torrent contains other files.
    pub others: bool,
}

/// Piece of a file, ready to send.
pub struct Chunk {
    pub mime: &'static str,
    pub start: u64,
    pub total: u64,
    pub bytes: Vec<u8>,
}

/// Kind of a file and served type, from its extension.
pub fn kind_of(path: &Path) -> (&'static str, Option<&'static str>) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (kind, mime) = match ext.as_str() {
        "mp4" | "m4v" => ("video", "video/mp4"),
        "webm" => ("video", "video/webm"),
        "mkv" => ("video", "video/x-matroska"),
        "mov" => ("video", "video/quicktime"),
        "ogv" => ("video", "video/ogg"),
        "avi" => ("video", "video/x-msvideo"),
        "ts" | "m2ts" => ("video", "video/mp2t"),
        "mp3" => ("audio", "audio/mpeg"),
        "m4a" | "m4b" | "aac" => ("audio", "audio/mp4"),
        "flac" => ("audio", "audio/flac"),
        "ogg" | "oga" | "opus" => ("audio", "audio/ogg"),
        "wav" => ("audio", "audio/wav"),
        "jpg" | "jpeg" => ("image", "image/jpeg"),
        "png" => ("image", "image/png"),
        "gif" => ("image", "image/gif"),
        "webp" => ("image", "image/webp"),
        "bmp" => ("image", "image/bmp"),
        "avif" => ("image", "image/avif"),
        "pdf" => ("pdf", "application/pdf"),
        // Shown as plain text, never interpreted (no HTML).
        "txt" | "nfo" | "srt" | "vtt" | "md" | "log" | "sub" | "ass" | "ssa" | "csv" | "json"
        | "xml" | "cue" | "m3u" | "m3u8" | "ini" | "sfv" | "md5" | "sha1" | "sha256" | "htm"
        | "html" | "svg" => ("texte", "text/plain; charset=utf-8"),
        _ => return ("autre", None),
    };
    (kind, Some(mime))
}

/// List of the files of a torrent whose metadata we have.
pub fn list(h: &ManagedTorrent, progress: &[u64]) -> Vec<FileEntry> {
    h.with_metadata(|m| {
        m.file_infos
            .iter()
            .enumerate()
            .map(|(index, f)| FileEntry {
                index,
                path: f.relative_filename.to_string_lossy().into_owned(),
                size: f.len,
                have: progress.get(index).copied().unwrap_or(0).min(f.len),
                kind: kind_of(&f.relative_filename).0,
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The biggest file, for the "Play" / "Open" button of the row.
pub fn main_file(h: &ManagedTorrent, progress: &[u64]) -> Option<MainFile> {
    h.with_metadata(|m| {
        let (index, f) = m.file_infos.iter().enumerate().max_by_key(|(_, f)| f.len)?;
        Some(MainFile {
            index,
            kind: kind_of(&f.relative_filename).0,
            ready: progress.get(index).is_some_and(|&p| p >= f.len),
            others: m.file_infos.len() > 1,
        })
    })
    .ok()
    .flatten()
}

impl Engine {
    pub fn files(&self, id: &str) -> anyhow::Result<Vec<FileEntry>> {
        let h = self.handle(id)?;
        Ok(list(&h, &h.stats().file_progress))
    }

    /// File on disk, and whether it is received in full.
    pub fn file_on_disk(
        &self,
        id: &str,
        index: usize,
    ) -> anyhow::Result<(std::path::PathBuf, bool)> {
        let h = self.handle(id)?;
        let have = h.stats().file_progress.get(index).copied().unwrap_or(0);
        let (rel, len) = h
            .with_metadata(|m| {
                m.file_infos
                    .get(index)
                    .map(|f| (f.relative_filename.clone(), f.len))
            })
            .ok()
            .flatten()
            .context("Fichier introuvable.")?;
        Ok((h.output_folder().join(rel), have >= len))
    }

    /// Reads `[start, end]` (inclusive bound, `CHUNK` at most) of a file,
    /// waiting at most `WAIT` for the pieces not received yet.
    pub fn read_file(
        &self,
        id: &str,
        index: usize,
        start: u64,
        end: Option<u64>,
    ) -> anyhow::Result<Chunk> {
        let h = self.handle(id)?;
        let (path, total) = h
            .with_metadata(|m| {
                m.file_infos
                    .get(index)
                    .map(|f| (f.relative_filename.clone(), f.len))
            })
            .ok()
            .flatten()
            .context("Fichier introuvable.")?;
        let mime = kind_of(&path)
            .1
            .context("Ce type de fichier ne s'ouvre pas dans Veldra Mesh.")?;
        if total == 0 {
            return Ok(Chunk {
                mime,
                start: 0,
                total,
                bytes: Vec::new(),
            });
        }
        anyhow::ensure!(start < total, "Plage demandée hors du fichier.");
        let last = end
            .unwrap_or(u64::MAX)
            .min(start + CHUNK - 1)
            .min(total - 1);
        anyhow::ensure!(last >= start, "Plage demandée invalide.");
        let len = (last - start + 1) as usize;
        // `timeout` is created inside the engine (it needs its clock).
        let read = self.rt.block_on(async move {
            tokio::time::timeout(WAIT, async move {
                let mut stream = h.stream(index).await?;
                stream.seek(SeekFrom::Start(start)).await?;
                let mut bytes = vec![0; len];
                stream.read_exact(&mut bytes).await?;
                anyhow::Ok(bytes)
            })
            .await
        });
        let bytes = match read {
            Ok(r) => r?,
            Err(_) => anyhow::bail!(
                "Ce passage n'est pas encore arrivé : le téléchargement est en pause \
                 ou aucune source ne l'envoie pour l'instant."
            ),
        };
        Ok(Chunk {
            mime,
            start,
            total,
            bytes,
        })
    }
}

/// Piece of a playable copy (complete MP4, already on disk).
pub fn read_ready(path: &Path, start: u64, end: Option<u64>) -> anyhow::Result<Chunk> {
    use std::io::{Read, Seek};
    let mut file = std::fs::File::open(path)?;
    let total = file.metadata()?.len();
    if total == 0 {
        return Ok(Chunk {
            mime: "video/mp4",
            start: 0,
            total,
            bytes: Vec::new(),
        });
    }
    anyhow::ensure!(start < total, "Plage demandée hors du fichier.");
    let last = end
        .unwrap_or(u64::MAX)
        .min(start + CHUNK - 1)
        .min(total - 1);
    anyhow::ensure!(last >= start, "Plage demandée invalide.");
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = vec![0; (last - start + 1) as usize];
    file.read_exact(&mut bytes)?;
    Ok(Chunk {
        mime: "video/mp4",
        start,
        total,
        bytes,
    })
}

/// `/v1/torrents/<fingerprint>/lire/<n>?debut=<a>&fin=<b>`: raw bytes, with
/// `Content-Range` (the client passes it on to the player). `None` for
/// another address.
pub fn answer_raw(
    engine: &Engine,
    request: &Request,
) -> Option<Response<std::io::Cursor<Vec<u8>>>> {
    let url = request.url();
    let rest = url.strip_prefix("/v1/torrents/")?;
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let [id, "lire", n] = path.split('/').collect::<Vec<_>>()[..] else {
        return None;
    };
    let header = |k: &str, v: &str| Header::from_bytes(k, v).expect("valid header");
    let fail = |code: u16, message: String| {
        Response::from_string(serde_json::json!({ "error": message }).to_string())
            .with_status_code(code)
            .with_header(header("Content-Type", "application/json"))
    };
    let param = |name: &str| {
        query
            .split('&')
            .filter_map(|p| p.split_once('='))
            .find(|(k, _)| *k == name)
            .and_then(|(_, v)| v.parse::<u64>().ok())
    };
    let Ok(index) = n.parse::<usize>() else {
        return Some(fail(400, "Fichier invalide.".into()));
    };
    // Playable copy prepared by FFmpeg (see `compat`), for the given language.
    let compat = query
        .split('&')
        .find_map(|p| p.strip_prefix("compat="))
        .map(str::to_owned);
    let (start, end) = (param("debut").unwrap_or(0), param("fin"));
    let read = match &compat {
        Some(lang) => crate::compat::ready(id, index, lang)
            .ok_or_else(|| anyhow::anyhow!("Copie lisible pas encore prête."))
            .and_then(|path| read_ready(&path, start, end)),
        None => engine.read_file(id, index, start, end),
    };
    let chunk = match read {
        Ok(c) => c,
        Err(e) => return Some(fail(400, e.to_string())),
    };
    let last = (chunk.start + chunk.bytes.len() as u64).saturating_sub(1);
    let range = format!("bytes {}-{last}/{}", chunk.start, chunk.total);
    Some(
        Response::from_data(chunk.bytes)
            .with_header(header("Content-Type", chunk.mime))
            .with_header(header("Content-Range", &range))
            .with_header(header("X-Content-Type-Options", "nosniff")),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_genres() {
        assert_eq!(
            kind_of(Path::new("Film.MKV")),
            ("video", Some("video/x-matroska"))
        );
        assert_eq!(kind_of(Path::new("a/b/livre.pdf")).0, "pdf");
        assert_eq!(
            kind_of(Path::new("page.html")).1,
            Some("text/plain; charset=utf-8")
        );
        assert_eq!(kind_of(Path::new("setup.exe")), ("autre", None));
        assert_eq!(kind_of(Path::new("script.sh")), ("autre", None));
        assert_eq!(kind_of(Path::new("sans-extension")), ("autre", None));
    }
}
