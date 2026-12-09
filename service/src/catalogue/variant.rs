//! Ce qui distingue deux versions d'une même œuvre, lu dans le nom du
//! torrent : « 1080p · MULTI · WEB · x265 ». Affiché sur la carte pour que
//! des doublons apparents se reconnaissent d'un coup d'œil.

/// Groupes reconnus, dans l'ordre d'affichage : le premier mot trouvé de
/// chaque groupe est gardé, sous sa forme affichée.
const GROUPS: &[&[(&str, &str)]] = &[
    &[
        ("2160p", "4K"),
        ("4k", "4K"),
        ("uhd", "4K"),
        ("1080p", "1080p"),
        ("1080i", "1080p"),
        ("720p", "720p"),
        ("576p", "SD"),
        ("480p", "SD"),
    ],
    &[
        ("multi", "MULTI"),
        ("truefrench", "VFF"),
        ("vff", "VFF"),
        ("vfq", "VFQ"),
        ("vf2", "VF2"),
        ("vfi", "VFI"),
        ("french", "VF"),
        ("vf", "VF"),
        ("vostfr", "VOSTFR"),
        ("subfrench", "VOSTFR"),
        ("vo", "VO"),
    ],
    &[
        ("remux", "REMUX"),
        ("bluray", "BluRay"),
        ("bdrip", "BluRay"),
        ("brrip", "BluRay"),
        ("webdl", "WEB"),
        ("web", "WEB"),
        ("webrip", "WEBRip"),
        ("hdtv", "HDTV"),
        ("dvdrip", "DVD"),
        ("dvd", "DVD"),
        ("hdcam", "CAM"),
        ("cam", "CAM"),
        ("ts", "CAM"),
    ],
    &[
        ("x265", "x265"),
        ("h265", "x265"),
        ("hevc", "x265"),
        ("x264", "x264"),
        ("h264", "x264"),
        ("avc", "x264"),
        ("av1", "AV1"),
    ],
    &[
        ("hdr10", "HDR"),
        ("hdr", "HDR"),
        ("dv", "DV"),
        ("dovi", "DV"),
    ],
    &[
        ("epub", "EPUB"),
        ("pdf", "PDF"),
        ("mobi", "MOBI"),
        ("azw3", "AZW3"),
        ("cbz", "CBZ"),
        ("cbr", "CBR"),
        ("flac", "FLAC"),
        ("mp3", "MP3"),
    ],
];

/// Les marques de version lues dans `name`, ou `None` s'il n'y en a pas.
pub fn of(name: &str) -> Option<String> {
    let lower = name.to_lowercase().replace("web-dl", "webdl");
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let found: Vec<&str> = GROUPS
        .iter()
        .filter_map(|group| {
            group
                .iter()
                .find(|(word, _)| words.contains(word))
                .map(|(_, shown)| *shown)
        })
        .collect();
    (!found.is_empty()).then(|| found.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_version_marks() {
        assert_eq!(
            of("300.2006.MULTi.1080p.BluRay.x265-GROUPE").as_deref(),
            Some("1080p · MULTI · BluRay · x265")
        );
        assert_eq!(
            of("300 (2006) TRUEFRENCH 2160p WEB-DL HDR").as_deref(),
            Some("4K · VFF · WEB · HDR")
        );
        assert_eq!(of("Le Petit Prince [EPUB]").as_deref(), Some("EPUB"));
        assert_eq!(of("Nosferatu 1922"), None);
    }
}
