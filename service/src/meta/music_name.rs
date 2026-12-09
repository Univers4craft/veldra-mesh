//! Noms d'albums tels qu'on les trouve dans les torrents, remis en forme
//! « Artiste - Album » avant le nettoyage commun : groupe de diffusion
//! (« -G11DF3 »), pseudo de l'uploadeur (« By LamaPower »), genre en tête
//! (« (R&B Soul) »), tirets collés (« Pink-Beautiful.Trauma »), année au
//! milieu (« Scorpions - 1978 - Tokyo Tapes »).

/// Mots de fin qui ne font pas partie de l'album.
const TAIL: &[&str] = &[
    "g11", "g11df3", "eichbaum", "axalar", "flac", "mp3", "web", "hi-res", "hires", "320kbps", "ep",
];

pub fn tidy(raw: &str) -> String {
    let mut s = raw.replace("&amp;", "&").replace('_', " ");
    // « [ Torrent911.io ] » : site de diffusion.
    if let Some(rest) = s.trim_start().strip_prefix('[') {
        if let Some((_, after)) = rest.split_once(']') {
            s = after.to_owned();
        }
    }
    // « (R&B Soul) The Weeknd » : genre en tête.
    let t = s.trim_start();
    if let Some(rest) = t.strip_prefix('(') {
        if let Some((_, after)) = rest.split_once(')') {
            s = after.to_owned();
        }
    }
    // « By LamaPower » : uploadeur en fin de nom.
    if let Some(i) = s.rfind(" By ").or_else(|| s.rfind(" by ")) {
        s.truncate(i);
    }
    let mut s = without_parentheses(&s);
    // Groupe collé en fin (« FLAC-G11DF3 », « -G11 »).
    loop {
        let trimmed = s.trim_end().trim_end_matches('-').trim_end();
        let (head, last) = match trimmed.rfind([' ', '-']) {
            Some(i) => (&trimmed[..i], &trimmed[i + 1..]),
            None => break,
        };
        if TAIL.contains(&last.to_lowercase().as_str()) && !head.trim().is_empty() {
            s = head.to_owned();
        } else {
            s = trimmed.to_owned();
            break;
        }
    }
    let parts: Vec<&str> = s
        .split(" - ")
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect();
    match parts.as_slice() {
        // « Scorpions - 1978 - Tokyo Tapes » : l'année du milieu part.
        [artist, middle @ .., album] if !middle.is_empty() => {
            let kept: Vec<&str> = middle.iter().copied().filter(|p| !is_year(p)).collect();
            let album = if kept.is_empty() {
                (*album).to_owned()
            } else if is_year(album) {
                kept.join(" - ")
            } else {
                format!("{} - {album}", kept.join(" - "))
            };
            format!("{artist} - {album}")
        }
        [_, _] => s,
        // Pas de « - » espacé : tirets collés.
        _ => glued(&s),
    }
}

/// « Pink-Beautiful.Trauma.2017 » → « Pink - Beautiful.Trauma.2017 » ;
/// « Aya-Nakamura-2017-Journal-intime » → « Aya Nakamura - Journal intime ».
fn glued(s: &str) -> String {
    let pieces: Vec<&str> = s.split('-').map(str::trim).collect();
    if pieces.len() < 2 {
        return s.to_owned();
    }
    if let Some(i) = pieces.iter().position(|p| is_year(p)).filter(|&i| i > 0) {
        if i + 1 < pieces.len() {
            return format!("{} - {}", pieces[..i].join(" "), pieces[i + 1..].join(" "));
        }
    }
    match pieces.as_slice() {
        [artist, rest @ ..] if !artist.is_empty() && artist.split_whitespace().count() <= 4 => {
            format!("{artist} - {}", rest.join("-"))
        }
        _ => s.to_owned(),
    }
}

fn without_parentheses(s: &str) -> String {
    let mut depth = 0u32;
    let out: String = s
        .chars()
        .filter(|c| match c {
            '(' | '[' => {
                depth += 1;
                false
            }
            ')' | ']' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect();
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_year(s: &str) -> bool {
    s.len() == 4 && s.parse::<u16>().is_ok_and(|y| (1900..=2035).contains(&y))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::meta::clean;

    #[test]
    fn album_names() {
        let cases = [
            (
                "[ OxTorrent.com ] Bob Marley - The Very Best Of (2009) By LamaPower",
                "Bob Marley - The Very Best Of",
            ),
            ("Brigitte Bardot - La danse FLAC-G11", "Brigitte Bardot - La danse"),
            (
                "[ Torrent911.io ] Kraftwerk-Tribal Gathering -G11DF3",
                "Kraftwerk - Tribal Gathering",
            ),
            (
                "[ OxTorrent.com ] (R&amp;B Soul) The Weeknd - After Hours - 2020  MP3",
                "The Weeknd - After Hours",
            ),
            (
                "[ Torrent911.rs ] Scorpions (Allemagne) - 1978 - Tokyo Tapes (50th Anniversary Deluxe Edition)",
                "Scorpions - Tokyo Tapes",
            ),
            ("[ Torrent911.net ] Pink-Beautiful.Trauma.2017", "Pink - Beautiful Trauma"),
            (
                "[ OxTorrent.com ] Aya-Nakamura-2017-Journal-intime",
                "Aya Nakamura - Journal intime",
            ),
            (
                "[ Torrent911.ac ] MC Solaar - Triptyque  Lueurs célestes FLAC-G11DF3",
                "MC Solaar - Triptyque Lueurs célestes",
            ),
            (
                "[ Torrent911.sk ] Vladimir Cosma - La chèvre (Bande originale du film) (1981-2009) [FLAC 16Bits - 44.1Khz]",
                "Vladimir Cosma - La chèvre",
            ),
            ("[ Torrent911.com ] Céline Dion-Essentials 2021", "Céline Dion - Essentials"),
            ("Garbage - Let All That We Imagine Be The Light -G11", "Garbage - Let All That We Imagine Be The Light"),
        ];
        for (raw, want) in cases {
            assert_eq!(clean(&tidy(raw)).title, want, "{raw}");
        }
    }
}
