//! .nfo file of a share: read from the shared folder, then added to the
//! listing so that others see it before downloading.
//!
//! Listings cap each detail at `MAX_DETAIL_VALUE` characters and
//! older versions of Veldra Mesh reject a listing with an unknown
//! field (the signature would no longer match). The text is therefore split
//! into "nfo.1", "nfo.2"... details: a listing with NFO stays readable
//! everywhere, and the interface glues the pieces back together.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use veldra_core::listing::{MAX_DETAILS, MAX_DETAIL_VALUE};

/// Beyond this, the .nfo is not read (it is probably not an NFO).
const MAX_FILE: u64 = 64 * 1024;
/// At most this many pieces: 6,000 characters, enough for an ordinary NFO.
const MAX_PARTS: usize = 6;
const PREFIX: &str = "nfo.";

/// Characters 0x80 to 0xFF of code page 437 (DOS), the one used by NFOs.
const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

/// The .nfo of a share: in the folder (then one level down), or next
/// to a single shared file (same name). The largest wins.
pub fn find(path: &Path) -> Option<PathBuf> {
    let is_nfo = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("nfo"));
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let candidates: Vec<PathBuf> = if path.is_dir() {
        let mut found = Vec::new();
        let mut dirs = Vec::new();
        for entry in std::fs::read_dir(path).ok()?.flatten().take(5_000) {
            let p = entry.path();
            if p.is_dir() {
                dirs.push(p);
            } else if is_nfo(&p) {
                found.push(p);
            }
        }
        if found.is_empty() {
            for dir in dirs.iter().take(200) {
                let Ok(list) = std::fs::read_dir(dir) else {
                    continue;
                };
                found.extend(
                    list.flatten()
                        .map(|e| e.path())
                        .filter(|p| is_nfo(p))
                        .take(20),
                );
            }
        }
        found
    } else {
        let sibling = path.with_extension("nfo");
        if sibling.is_file() {
            vec![sibling]
        } else {
            Vec::new()
        }
    };
    candidates
        .into_iter()
        .filter(|p| (1..=MAX_FILE).contains(&size(p)))
        .max_by_key(|p| size(p))
}

/// Readable text of an NFO: UTF-8 if it is, otherwise code page 437.
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let raw = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => {
            let high: Vec<char> = CP437_HIGH.chars().collect();
            bytes
                .iter()
                .map(|&b| {
                    if b < 0x80 {
                        b as char
                    } else {
                        high[usize::from(b - 0x80)]
                    }
                })
                .collect()
        }
    };
    clean(&raw)
}

/// Line endings unified, control characters removed, trailing whitespace
/// and blank lines at the start and end removed.
fn clean(text: &str) -> String {
    let lines: Vec<String> = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .split('\n')
        .map(|l| {
            l.chars()
                .map(|c| if c == '\t' { ' ' } else { c })
                .filter(|c| !c.is_control())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect();
    let first = lines
        .iter()
        .position(|l| !l.is_empty())
        .unwrap_or(lines.len());
    let last = lines
        .iter()
        .rposition(|l| !l.is_empty())
        .map_or(first, |i| i + 1);
    lines[first..last.max(first)].join("\n")
}

/// Reads and cleans the .nfo of a share, if there is one.
pub fn read(path: &Path) -> Option<String> {
    let file = find(path)?;
    let text = decode(&std::fs::read(file).ok()?);
    (!text.trim().is_empty()).then_some(text)
}

/// Splits the NFO into "nfo.1"... details without exceeding `room` details.
pub fn to_details(text: &str, room: usize) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(MAX_DETAIL_VALUE)
        .take(MAX_PARTS.min(room))
        .enumerate()
        .map(|(i, part)| (format!("{PREFIX}{}", i + 1), part.iter().collect()))
        .collect()
}

/// Adds the NFO to a listing's details, in the room that remains.
pub fn add_to(details: &mut BTreeMap<String, String>, text: &str) {
    details.retain(|k, _| !k.starts_with(PREFIX));
    let room = MAX_DETAILS.saturating_sub(details.len());
    details.extend(to_details(text, room));
}

/// Removes NFO pieces (the last ones first) until back under
/// the listing's details cap.
pub fn fit(details: &mut BTreeMap<String, String>) {
    while details.len() > MAX_DETAILS {
        let Some(last) = parts(details).last().map(|(k, _)| k.clone()) else {
            return;
        };
        details.remove(&last);
    }
}

fn parts(details: &BTreeMap<String, String>) -> Vec<(String, &String)> {
    let mut parts: Vec<(usize, String, &String)> = details
        .iter()
        .filter_map(|(k, v)| {
            let n = k.strip_prefix(PREFIX)?.parse::<usize>().ok()?;
            Some((n, k.clone(), v))
        })
        .collect();
    parts.sort_by_key(|(n, _, _)| *n);
    parts.into_iter().map(|(_, k, v)| (k, v)).collect()
}

/// Glues the NFO of a listing back together from its details.
pub fn from_details(details: &BTreeMap<String, String>) -> Option<String> {
    let text: String = parts(details)
        .into_iter()
        .map(|(_, v)| v.as_str())
        .collect();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dos_nfo_becomes_readable() {
        let text = decode(b"\r\n\xdb\xdb\xb2 RELEASE \xb2\xdb\xdb  \r\n  Vid\x82o : 1080p\r\n\r\n");
        assert_eq!(text, "██▓ RELEASE ▓██\n  Vidéo : 1080p");
        assert_eq!(decode("déjà en UTF-8 ✓".as_bytes()), "déjà en UTF-8 ✓");
    }

    #[test]
    fn splits_and_reassembles() {
        let long: String = "abcdefghij\n".repeat(700);
        let mut details = BTreeMap::from([("resolution".to_owned(), "1080p".to_owned())]);
        add_to(&mut details, &long);
        assert_eq!(details.len(), 1 + MAX_PARTS);
        assert!(details
            .values()
            .all(|v| v.chars().count() <= MAX_DETAIL_VALUE));
        let back = from_details(&details).unwrap();
        assert_eq!(
            back,
            long.chars()
                .take(MAX_PARTS * MAX_DETAIL_VALUE)
                .collect::<String>()
        );
        // More than 9 pieces: the order stays numeric, not alphabetical.
        let many: BTreeMap<_, _> = (1..=12)
            .map(|i| (format!("nfo.{i}"), i.to_string()))
            .collect();
        assert_eq!(from_details(&many).unwrap(), "123456789101112");
    }

    #[test]
    fn fit_removes_the_last_pieces() {
        let mut details: BTreeMap<_, _> = (0..MAX_DETAILS - 2)
            .map(|i| (format!("k{i}"), "v".to_owned()))
            .collect();
        details.extend((1..=4).map(|i| (format!("nfo.{i}"), i.to_string())));
        fit(&mut details);
        assert_eq!(details.len(), MAX_DETAILS);
        assert_eq!(from_details(&details).unwrap(), "12");
    }

    #[test]
    fn finds_the_nfo_of_a_folder_or_a_file() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Film.mkv"), b"x").unwrap();
        assert!(find(dir.path()).is_none());
        std::fs::create_dir(dir.path().join("Extras")).unwrap();
        std::fs::write(dir.path().join("Extras/info.NFO"), b"bas").unwrap();
        assert!(find(dir.path()).unwrap().ends_with("Extras/info.NFO"));
        std::fs::write(dir.path().join("Film.nfo"), b"haut").unwrap();
        assert_eq!(read(dir.path()).unwrap(), "haut");
        assert_eq!(read(&dir.path().join("Film.mkv")).unwrap(), "haut");
    }
}
