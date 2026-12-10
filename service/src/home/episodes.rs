//! Episode key of a torrent name ("S01E02", "S01" for a whole
//! season) and choice of the wanted quality.

use crate::release_name;

/// Season and episode of a name; `None` for the episode of a whole season.
pub fn parse(name: &str) -> Option<(u16, Option<u16>)> {
    let r = release_name::parse(name);
    Some((r.season?, r.episode))
}

pub fn key(season: u16, episode: Option<u16>) -> String {
    match episode {
        Some(e) => format!("S{season:02}E{e:02}"),
        None => format!("S{season:02}"),
    }
}

/// Episode key of a name, if it has one.
pub fn key_of(name: &str) -> Option<String> {
    parse(name).map(|(s, e)| key(s, e))
}

/// Offered qualities (empty: any).
pub const QUALITIES: [&str; 4] = ["", "720p", "1080p", "2160p"];

pub fn matches_quality(name: &str, quality: &str) -> bool {
    let name = name.to_lowercase();
    match quality {
        "" => true,
        "2160p" => ["2160p", "4k", "uhd"].iter().any(|q| name.contains(q)),
        q => name.contains(q),
    }
}

/// True if `have` (episodes and whole seasons owned) covers the episode.
pub fn owned(have: &std::collections::BTreeSet<String>, season: u16, episode: u16) -> bool {
    have.contains(&key(season, Some(episode))) || have.contains(&key(season, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_and_quality() {
        assert_eq!(
            key_of("Lupin.S03E01.FRENCH.1080p.WEB").as_deref(),
            Some("S03E01")
        );
        assert_eq!(key_of("Lupin.S02.FRENCH.720p").as_deref(), Some("S02"));
        assert_eq!(key_of("Matrix.1999.1080p"), None);
        assert!(matches_quality("Lupin.S03E01.1080p", "1080p"));
        assert!(!matches_quality("Lupin.S03E01.720p", "1080p"));
        assert!(matches_quality("Lupin.S03E01.4K.HDR", "2160p"));
        let have = ["S01".to_owned(), "S02E03".to_owned()]
            .into_iter()
            .collect();
        assert!(owned(&have, 1, 7));
        assert!(owned(&have, 2, 3));
        assert!(!owned(&have, 2, 4));
    }
}
