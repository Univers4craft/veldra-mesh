//! Fichier .nfo d'un partage : lu dans le dossier partagé, puis ajouté à la
//! fiche pour que les autres le voient avant de télécharger.
//!
//! Les fiches plafonnent chaque détail à `MAX_DETAIL_VALUE` caractères et
//! les anciennes versions de Veldra Mesh rejettent une fiche avec un champ
//! inconnu (la signature ne correspondrait plus). Le texte est donc découpé
//! dans des détails « nfo.1 », « nfo.2 »… : une fiche avec NFO reste lisible
//! partout, et l'interface recolle les morceaux.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use veldra_core::fiche::{MAX_DETAILS, MAX_DETAIL_VALUE};

/// Au-delà, le .nfo n'est pas lu (ce n'est sans doute pas un NFO).
const MAX_FILE: u64 = 64 * 1024;
/// Morceaux au plus : 6 000 caractères, assez pour un NFO ordinaire.
const MAX_PARTS: usize = 6;
const PREFIX: &str = "nfo.";

/// Caractères 0x80 à 0xFF de la page de code 437 (DOS), celle des NFO.
const CP437_HIGH: &str = "ÇüéâäàåçêëèïîìÄÅÉæÆôöòûùÿÖÜ¢£¥₧ƒáíóúñÑªº¿⌐¬½¼¡«»░▒▓│┤╡╢╖╕╣║╗╝╜╛┐└┴┬├─┼╞╟╚╔╩╦╠═╬╧╨╤╥╙╘╒╓╫╪┘┌█▄▌▐▀αßΓπΣσµτΦΘΩδ∞φε∩≡±≥≤⌠⌡÷≈°∙·√ⁿ²■\u{a0}";

/// Le .nfo d'un partage : dans le dossier (puis un niveau plus bas), ou à
/// côté d'un fichier partagé seul (même nom). Le plus gros l'emporte.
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

/// Texte lisible d'un NFO : UTF-8 s'il l'est, sinon page de code 437.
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

/// Fins de ligne unifiées, caractères de contrôle retirés, espaces de fin
/// de ligne et lignes vides du début et de la fin enlevés.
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

/// Lit et nettoie le .nfo d'un partage, s'il y en a un.
pub fn read(path: &Path) -> Option<String> {
    let file = find(path)?;
    let text = decode(&std::fs::read(file).ok()?);
    (!text.trim().is_empty()).then_some(text)
}

/// Découpe le NFO en détails « nfo.1 »… sans dépasser `room` détails.
pub fn to_details(text: &str, room: usize) -> Vec<(String, String)> {
    let chars: Vec<char> = text.chars().collect();
    chars
        .chunks(MAX_DETAIL_VALUE)
        .take(MAX_PARTS.min(room))
        .enumerate()
        .map(|(i, part)| (format!("{PREFIX}{}", i + 1), part.iter().collect()))
        .collect()
}

/// Ajoute le NFO aux détails d'une fiche, dans la place qui reste.
pub fn add_to(details: &mut BTreeMap<String, String>, text: &str) {
    details.retain(|k, _| !k.starts_with(PREFIX));
    let room = MAX_DETAILS.saturating_sub(details.len());
    details.extend(to_details(text, room));
}

/// Retire des morceaux de NFO (les derniers d'abord) jusqu'à revenir sous
/// le plafond de détails d'une fiche.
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

/// Recolle le NFO d'une fiche à partir de ses détails.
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
    fn un_nfo_dos_devient_lisible() {
        let text = decode(b"\r\n\xdb\xdb\xb2 RELEASE \xb2\xdb\xdb  \r\n  Vid\x82o : 1080p\r\n\r\n");
        assert_eq!(text, "██▓ RELEASE ▓██\n  Vidéo : 1080p");
        assert_eq!(decode("déjà en UTF-8 ✓".as_bytes()), "déjà en UTF-8 ✓");
    }

    #[test]
    fn decoupe_et_recolle() {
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
        // Plus de 9 morceaux : l'ordre reste numérique, pas alphabétique.
        let many: BTreeMap<_, _> = (1..=12)
            .map(|i| (format!("nfo.{i}"), i.to_string()))
            .collect();
        assert_eq!(from_details(&many).unwrap(), "123456789101112");
    }

    #[test]
    fn fit_retire_les_derniers_morceaux() {
        let mut details: BTreeMap<_, _> = (0..MAX_DETAILS - 2)
            .map(|i| (format!("k{i}"), "v".to_owned()))
            .collect();
        details.extend((1..=4).map(|i| (format!("nfo.{i}"), i.to_string())));
        fit(&mut details);
        assert_eq!(details.len(), MAX_DETAILS);
        assert_eq!(from_details(&details).unwrap(), "12");
    }

    #[test]
    fn trouve_le_nfo_d_un_dossier_ou_d_un_fichier() {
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
