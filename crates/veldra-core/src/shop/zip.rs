//! Lecture d'une archive .zip de plugin, sans rien écrire sur le disque.
//!
//! Volontairement petite et stricte : fichiers « stockés » ou « deflate »
//! seulement, pas de zip64, pas de chiffrement, tailles et nombre de
//! fichiers bornés avant toute décompression (une bombe zip est refusée),
//! chemins relatifs simples (jamais `..`, ni chemin absolu, ni `\`).

use std::collections::BTreeMap;

/// Fichiers au plus dans une archive.
pub const MAX_ENTRIES: usize = 300;
/// Taille d'un fichier une fois décompressé, et de tous ensemble.
pub const MAX_ENTRY: u64 = 10 * 1024 * 1024;
pub const MAX_TOTAL: u64 = 24 * 1024 * 1024;
pub const MAX_PATH: usize = 200;

const EOCD: u32 = 0x0605_4b50;
const CENTRAL: u32 = 0x0201_4b50;
const LOCAL: u32 = 0x0403_4b50;

/// Un fichier de l'archive, avant décompression.
#[derive(Debug, Clone)]
pub struct Entry {
    method: u16,
    crc: u32,
    compressed: u64,
    pub size: u64,
    local_offset: u64,
}

/// Table des fichiers d'une archive (chemin → entrée).
#[derive(Debug, Clone)]
pub struct Archive<'a> {
    bytes: &'a [u8],
    pub entries: BTreeMap<String, Entry>,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

/// Chemin admis : segments faits de lettres, chiffres, `.`, `_`, `-`, sans
/// segment vide ni `.`/`..`.
pub fn path_ok(path: &str) -> bool {
    !path.is_empty()
        && path.len() <= MAX_PATH
        && path.split('/').all(|seg| {
            !seg.is_empty()
                && seg != "."
                && seg != ".."
                && seg
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-'))
        })
}

impl<'a> Archive<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, &'static str> {
        const BAD: &str = "archive .zip illisible";
        // Fin du répertoire central : cherchée dans les 64 derniers Ko.
        let start = bytes.len().saturating_sub(22 + 65_535);
        let eocd = (start..bytes.len().saturating_sub(21))
            .rev()
            .find(|&i| u32_at(bytes, i) == Some(EOCD))
            .ok_or(BAD)?;
        let count = usize::from(u16_at(bytes, eocd + 10).ok_or(BAD)?);
        let dir_size = u32_at(bytes, eocd + 12).ok_or(BAD)? as usize;
        let dir_start = u32_at(bytes, eocd + 16).ok_or(BAD)? as usize;
        if count > MAX_ENTRIES {
            return Err("trop de fichiers dans l'archive");
        }
        if dir_start
            .checked_add(dir_size)
            .map_or(true, |end| end > eocd)
        {
            return Err(BAD);
        }
        let mut entries = BTreeMap::new();
        let mut total = 0u64;
        let mut at = dir_start;
        for _ in 0..count {
            if u32_at(bytes, at) != Some(CENTRAL) {
                return Err(BAD);
            }
            let flags = u16_at(bytes, at + 8).ok_or(BAD)?;
            let method = u16_at(bytes, at + 10).ok_or(BAD)?;
            let crc = u32_at(bytes, at + 16).ok_or(BAD)?;
            let compressed = u32_at(bytes, at + 20).ok_or(BAD)?;
            let size = u32_at(bytes, at + 24).ok_or(BAD)?;
            let name_len = usize::from(u16_at(bytes, at + 28).ok_or(BAD)?);
            let extra_len = usize::from(u16_at(bytes, at + 30).ok_or(BAD)?);
            let comment_len = usize::from(u16_at(bytes, at + 32).ok_or(BAD)?);
            let local = u32_at(bytes, at + 42).ok_or(BAD)?;
            let name = bytes.get(at + 46..at + 46 + name_len).ok_or(BAD)?;
            at += 46 + name_len + extra_len + comment_len;
            if flags & 1 != 0 {
                return Err("archive chiffrée refusée");
            }
            if compressed == u32::MAX || size == u32::MAX || local == u32::MAX {
                return Err("archive zip64 refusée");
            }
            let name = std::str::from_utf8(name).map_err(|_| "nom de fichier illisible")?;
            if name.ends_with('/') || is_junk(name) {
                continue; // dossier, ou fichier ajouté par le système
            }
            if !path_ok(name) {
                return Err("nom de fichier refusé (lettres, chiffres, . _ - et / seulement)");
            }
            if !matches!(method, 0 | 8) {
                return Err("compression non prise en charge (stockée ou deflate seulement)");
            }
            let size = u64::from(size);
            total += size;
            if size > MAX_ENTRY || total > MAX_TOTAL {
                return Err("archive trop lourde une fois décompressée");
            }
            let entry = Entry {
                method,
                crc,
                compressed: u64::from(compressed),
                size,
                local_offset: u64::from(local),
            };
            if entries.insert(name.to_owned(), entry).is_some() {
                return Err("fichier en double dans l'archive");
            }
        }
        Ok(Self {
            bytes,
            entries: strip_root(entries),
        })
    }

    /// Octets d'un fichier, décompressés et vérifiés (taille et CRC-32).
    pub fn read(&self, path: &str) -> Result<Vec<u8>, &'static str> {
        const BAD: &str = "fichier de l'archive illisible";
        let e = self
            .entries
            .get(path)
            .ok_or("fichier absent de l'archive")?;
        let at = usize::try_from(e.local_offset).map_err(|_| BAD)?;
        if u32_at(self.bytes, at) != Some(LOCAL) {
            return Err(BAD);
        }
        let name_len = usize::from(u16_at(self.bytes, at + 26).ok_or(BAD)?);
        let extra_len = usize::from(u16_at(self.bytes, at + 28).ok_or(BAD)?);
        let data = at + 30 + name_len + extra_len;
        let len = usize::try_from(e.compressed).map_err(|_| BAD)?;
        let raw = self.bytes.get(data..data + len).ok_or(BAD)?;
        let size = usize::try_from(e.size).map_err(|_| BAD)?;
        let out = match e.method {
            0 => raw.to_vec(),
            _ => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size).map_err(|_| BAD)?,
        };
        if out.len() != size || crc32(&out) != e.crc {
            return Err(BAD);
        }
        Ok(out)
    }
}

/// Fichiers que macOS ou Windows glissent dans une archive : ignorés.
fn is_junk(name: &str) -> bool {
    let base = name.rsplit('/').next().unwrap_or(name);
    name.starts_with("__MACOSX/")
        || base.starts_with("._")
        || matches!(base, ".DS_Store" | "Thumbs.db" | "desktop.ini")
}

/// Une archive faite en compressant un dossier met tout dans ce dossier :
/// s'il n'y a qu'un dossier de premier niveau et que `manifest.json` y est,
/// on le retire des chemins.
fn strip_root(entries: BTreeMap<String, Entry>) -> BTreeMap<String, Entry> {
    if entries.contains_key("manifest.json") {
        return entries;
    }
    let Some(top) = entries
        .keys()
        .next()
        .and_then(|k| k.split_once('/'))
        .map(|(t, _)| format!("{t}/"))
    else {
        return entries;
    };
    let single = entries.keys().all(|k| k.starts_with(&top))
        && entries.contains_key(&format!("{top}manifest.json"));
    if !single {
        return entries;
    }
    entries
        .into_iter()
        .map(|(k, e)| (k[top.len()..].to_owned(), e))
        .collect()
}

/// CRC-32 (IEEE), celui des archives zip.
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

/// Fabrique une archive (compressée en deflate si `compress`) : pour les
/// essais et pour l'exemple de plugin.
pub fn write(files: &[(&str, &[u8])], compress: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, raw) in files {
        let offset = out.len() as u32;
        let crc = crc32(raw);
        let packed = if compress {
            miniz_oxide::deflate::compress_to_vec(raw, 6)
        } else {
            raw.to_vec()
        };
        let data = &packed;
        let method: u16 = if compress { 8 } else { 0 };
        let header = |sig: u32, central: bool| {
            let mut h = sig.to_le_bytes().to_vec();
            if central {
                h.extend(20u16.to_le_bytes());
            }
            h.extend(20u16.to_le_bytes()); // version
            h.extend(0u16.to_le_bytes()); // drapeaux
            h.extend(method.to_le_bytes());
            h.extend(0u32.to_le_bytes()); // heure et date
            h.extend(crc.to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((raw.len() as u32).to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // champ extra
            if central {
                h.extend([0u8; 10]); // commentaire, disque, attributs
                h.extend(offset.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(header(LOCAL, false));
        out.extend_from_slice(data);
        central.extend(header(CENTRAL, true));
    }
    let dir_start = out.len() as u32;
    out.extend(&central);
    out.extend(EOCD.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(dir_start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    out
}
