//! "Automatic" category of .torrent folders: we guess what each torrent
//! contains from its files (the type that weighs the most) and its name
//! (series marks, game or software words). When in
//! doubt, "Other". TMDB then confirms movies and series.

use std::collections::BTreeMap;

use veldra_core::listing::Category;

use crate::release_name;

/// What a torrent contains: bytes per extension (in lowercase) and
/// number of real videos.
#[derive(Debug, Default)]
pub struct Contents {
    bytes: BTreeMap<String, u64>,
    videos: usize,
}

impl Contents {
    pub fn add(&mut self, file_name: &str, length: u64) {
        let ext = file_name
            .rsplit_once('.')
            .map(|(_, e)| e.to_ascii_lowercase())
            .unwrap_or_default();
        // A small video (trailer, bonus) does not count as an episode.
        if VIDEO.contains(&ext.as_str()) && length > 50 * 1024 * 1024 {
            self.videos += 1;
        }
        *self.bytes.entry(ext).or_default() += length;
    }

    /// Number of real videos (without trailers or bonuses).
    pub fn videos(&self) -> usize {
        self.videos
    }
}

/// Videos from which we have a season rather than a movie.
const EPISODES: usize = 4;

const VIDEO: [&str; 14] = [
    "mkv", "mp4", "avi", "m4v", "mov", "wmv", "ts", "m2ts", "webm", "mpg", "mpeg", "vob", "flv",
    "divx",
];
const AUDIO: [&str; 12] = [
    "mp3", "flac", "ogg", "opus", "m4a", "aac", "wav", "ape", "alac", "wv", "dsf", "wma",
];
const BOOK: [&str; 8] = ["epub", "mobi", "azw3", "azw", "cbr", "cbz", "fb2", "djvu"];
const DOCUMENT: [&str; 6] = ["pdf", "doc", "docx", "odt", "txt", "ppt"];
const SOFTWARE: [&str; 9] = [
    "exe", "msi", "dmg", "apk", "deb", "rpm", "appimage", "pkg", "bin",
];
const GAME: [&str; 4] = ["nsp", "xci", "nds", "3ds"];
const IMAGE: [&str; 9] = [
    "jpg", "jpeg", "png", "gif", "webp", "tif", "tiff", "cr2", "nef",
];
/// Content still packed: only the name can help.
const PACKED: [&str; 4] = ["zip", "rar", "7z", "iso"];

/// Game words. "REPACK" or "Reloaded" are also read in movie and series
/// names: they only count in the absence of video marks
/// (1080p, x264, S01E02...).
const GAME_WORDS: [&str; 22] = [
    "mephisto",
    "steampunks",
    "mbc",
    "repack",
    "toed",
    "dopeman",
    "reloaded",
    "goty",
    "fitgirl",
    "dodi",
    "elamigos",
    "gog",
    "codex",
    "skidrow",
    "plaza",
    "rune",
    "tenoke",
    "empress",
    "flt",
    "razor1911",
    "ryujinx",
    "yuzu",
];
const SOFTWARE_WORDS: [&str; 15] = [
    "serial",
    "activated",
    "préactivé",
    "crack",
    "keygen",
    "portable",
    "x64",
    "x86",
    "win64",
    "win32",
    "activator",
    "preactivated",
    "unlocker",
    "macos",
    "setup",
];
const MUSIC_WORDS: [&str; 6] = [
    "discographie",
    "discography",
    "album",
    "320kbps",
    "flac",
    "mp3",
];
const BOOK_WORDS: [&str; 5] = ["ebook", "epub", "librivox", "audiobook", "roman"];

/// Minimum share of the dominant type to decide without hesitation.
const SURE: f64 = 0.6;

pub fn guess(name: &str, files: &Contents) -> Category {
    let words: Vec<String> = name
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
    let total: u64 = files.bytes.values().sum();
    let share = |list: &[&str]| -> f64 {
        if total == 0 {
            return 0.0;
        }
        let bytes: u64 = files
            .bytes
            .iter()
            .filter(|(ext, _)| list.contains(&ext.as_str()))
            .map(|(_, n)| n)
            .sum();
        bytes as f64 / total as f64
    };
    let release = release_name::parse(name);
    let video_marks = has(&VIDEO_WORDS) || release.series;
    let game = has(&GAME_WORDS) && !video_marks;
    if share(&VIDEO) >= SURE {
        if game {
            return Category::Game;
        }
        return if release.series || files.videos >= EPISODES {
            Category::Series
        } else {
            Category::Film
        };
    }
    if share(&AUDIO) >= SURE {
        // Audio book: audio, but a book.
        return if has(&BOOK_WORDS) {
            Category::Book
        } else {
            Category::Music
        };
    }
    if share(&BOOK) >= SURE {
        return Category::Book;
    }
    if share(&GAME) >= SURE {
        return Category::Game;
    }
    if share(&SOFTWARE) >= SURE || share(&PACKED) >= SURE {
        if game {
            return Category::Game;
        }
        if has(&SOFTWARE_WORDS) || share(&SOFTWARE) >= SURE {
            return Category::Software;
        }
    }
    if share(&DOCUMENT) >= SURE {
        return if has(&BOOK_WORDS) {
            Category::Book
        } else {
            Category::Document
        };
    }
    if share(&IMAGE) >= SURE {
        return Category::Image;
    }
    // Mixed or unknown files: the name alone, if it is clear.
    if game {
        Category::Game
    } else if has(&MUSIC_WORDS) {
        Category::Music
    } else if release.series {
        Category::Series
    } else {
        Category::Other
    }
}

/// Technical marks of a video in a release name.
const VIDEO_WORDS: [&str; 16] = [
    "1080p",
    "720p",
    "2160p",
    "480p",
    "bluray",
    "bdrip",
    "brrip",
    "webrip",
    "webdl",
    "hdtv",
    "dvdrip",
    "x264",
    "x265",
    "hevc",
    "truefrench",
    "vostfr",
];

/// Category from the name alone, when it leaves no doubt; `None`
/// otherwise (an info source will decide).
pub fn by_name(name: &str) -> Option<Category> {
    let lower = name.to_lowercase().replace("web-dl", "webdl");
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let has = |list: &[&str]| words.iter().any(|w| list.contains(w));
    let ext = |list: &[&str]| words.last().is_some_and(|w| list.contains(w));
    let release = release_name::parse(name);
    let video = has(&VIDEO_WORDS) || ext(&VIDEO);
    if ext(&GAME) || (has(&GAME_WORDS) && !video && !release.series) {
        return Some(Category::Game);
    }
    if has(&SOFTWARE_WORDS) || ext(&SOFTWARE) || words.contains(&"préactivé") {
        return Some(Category::Software);
    }
    if has(&BOOK_WORDS) || ext(&BOOK) {
        return Some(Category::Book);
    }
    if has(&MUSIC_WORDS) || ext(&AUDIO) {
        return Some(Category::Music);
    }
    if release.series {
        return Some(Category::Series);
    }
    if video {
        return Some(Category::Film);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, u64)]) -> Contents {
        let mut out = Contents::default();
        for (name, len) in list {
            out.add(name, *len);
        }
        out
    }

    const GB: u64 = 1024 * 1024 * 1024;

    #[test]
    fn guesses_the_category() {
        let film = files(&[("Dune.mkv", 4 * GB), ("Dune.nfo", 10)]);
        assert_eq!(guess("Dune.Part.Two.2024.1080p", &film), Category::Film);
        let season = files(&[
            ("e01.mkv", GB),
            ("e02.mkv", GB),
            ("e03.mkv", GB),
            ("e04.mkv", GB),
        ]);
        assert_eq!(
            guess("Prison School 720p FRENCH", &season),
            Category::Series
        );
        let un_episode = files(&[("x.mkv", GB)]);
        assert_eq!(
            guess("Fallout.2024.S02E07.FRENCH", &un_episode),
            Category::Series
        );
        let album = files(&[("01.flac", 30_000_000), ("cover.jpg", 500_000)]);
        assert_eq!(guess("Michel Sardou - Best Of", &album), Category::Music);
        let audiobook = files(&[("01.mp3", 30_000_000)]);
        assert_eq!(guess("Dumas LibriVox", &audiobook), Category::Book);
        let game = files(&[("setup.exe", 10_000_000), ("data.bin", 4 * GB)]);
        assert_eq!(guess("Hades II [FitGirl Repack]", &game), Category::Game);
        let software = files(&[("setup.exe", 400_000_000)]);
        assert_eq!(guess("Filmora 14 x64", &software), Category::Software);
        let archive = files(&[("pack.zip", GB)]);
        assert_eq!(guess("Pack effets", &archive), Category::Other);
        let revue = files(&[("n42.pdf", 20_000_000)]);
        assert_eq!(guess("Science et Vie 42", &revue), Category::Document);
        let bd = files(&[("t1.cbz", 90_000_000)]);
        assert_eq!(guess("Asterix", &bd), Category::Book);
        assert_eq!(guess("Inconnu", &Contents::default()), Category::Other);
    }

    #[test]
    fn guesses_from_the_name() {
        assert_eq!(by_name("Hades II [FitGirl Repack]"), Some(Category::Game));
        assert_eq!(
            by_name("Deadpool.2016.REPACK.FRENCH.1080p.BluRay.x264"),
            Some(Category::Film)
        );
        assert_eq!(
            by_name("One.Piece.S01.REPACK.MULTi.1080p.WEB"),
            Some(Category::Series)
        );
        assert_eq!(
            by_name("The.Matrix.Reloaded.2003.1080p.BluRay"),
            Some(Category::Film)
        );
        assert_eq!(
            by_name("[ Torrent911.io ] Nitro PDF Pro 14.13 Win Multi x64 Préactivé"),
            Some(Category::Software)
        );
        assert_eq!(
            by_name("Dune.Part.Two.2024.1080p.WEB-DL"),
            Some(Category::Film)
        );
        assert_eq!(by_name("Fallout.S02E07.FRENCH"), Some(Category::Series));
        assert_eq!(
            by_name("Michel Sardou - Discographie"),
            Some(Category::Music)
        );
        assert_eq!(by_name("Revo Uninstaller Pro 4.1.5"), None);
    }
}
