//! Analyse d'un nom de release (fichier, dossier, titre de flux RSS) :
//! « [YTS.MX] Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.x265-GRP »
//! → titre « Dune Part Two », année 2024.
//!
//! On retire le site en tête, les étiquettes techniques (qualité, source,
//! codec, audio, langue, drapeaux de release) et le groupe en fin. On repère
//! l'année et les marques de série (S01E02, S01, 1x02, « Saison 2 »,
//! « Season 2 », « Intégrale »), même si la fiche est rangée dans les films.

/// Ce qu'on peut tirer d'un nom de release.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Release {
    pub title: String,
    pub year: Option<u16>,
    pub season: Option<u16>,
    pub episode: Option<u16>,
    /// Marque de série trouvée (épisode, saison, intégrale).
    pub series: bool,
    /// Visiblement pas un film ni une série (logiciel, jeu, magazine,
    /// album) : inutile de chercher sur TMDB.
    pub not_video: bool,
}

/// Extensions de fichiers qui ne sont pas des vidéos.
const NOT_VIDEO_EXT: [&str; 16] = [
    "pdf", "epub", "cbr", "cbz", "iso", "exe", "msi", "dmg", "apk", "zip", "rar", "7z", "mp3",
    "flac", "nsp", "xci",
];

/// Mots qui signalent un logiciel, un jeu ou de la musique.
const NOT_VIDEO_WORDS: [&str; 27] = [
    "crack",
    "crackfix",
    "keygen",
    "fitgirl",
    "dodi",
    "elamigos",
    "ryujinx",
    "préactivé",
    "preactive",
    "x64",
    "x86",
    "win64",
    "win32",
    "discographie",
    "discography",
    "320kbps",
    "unlocker",
    "portable",
    "g11",
    "g11df3",
    "librivox",
    "ebook",
    "ebookscan",
    "album",
    "patch",
    "chovka",
    "notarized",
];

/// Sites de téléchargement souvent collés devant le titre.
const SITES: [&str; 26] = [
    "torrent911",
    "torrent9",
    "oxtorrent",
    "yggtorrent",
    "ygg",
    "cpasbien",
    "zetorrents",
    "t411",
    "zone-telechargement",
    "wawacity",
    "rarbg",
    "yts",
    "yify",
    "eztv",
    "ettv",
    "1337x",
    "torrentgalaxy",
    "tgx",
    "extratorrent",
    "limetorrents",
    "torlock",
    "magnetdl",
    "glodls",
    "skidrow",
    "smartorrent",
    "gktorrent",
];

/// Extensions de domaine qui suivent un nom de site (« Torrent911 lol »).
const TLDS: [&str; 24] = [
    "com", "net", "org", "fr", "io", "to", "mx", "cc", "ws", "lol", "xyz", "tv", "me", "eu", "in",
    "my", "ke", "gs", "gy", "ps", "ph", "si", "nz", "info",
];

/// Étiquettes techniques, comparées en minuscules.
const NOISE: &[&str] = &[
    // Définition et image.
    "480p",
    "576p",
    "720p",
    "1080p",
    "1080i",
    "2160p",
    "4320p",
    "4k",
    "8k",
    "uhd",
    "fhd",
    "hd",
    "hdr",
    "hdr10",
    "hdr10+",
    "hdr10plus",
    "dv",
    "dovi",
    "sdr",
    "10bit",
    "10bits",
    "8bit",
    "hlg",
    "imax", // Source.
    "bluray",
    "blu-ray",
    "bdrip",
    "brrip",
    "bdremux",
    "remux",
    "bd",
    "bd25",
    "bd50",
    "web",
    "web-dl",
    "webdl",
    "webrip",
    "web-rip",
    "hdtv",
    "hdrip",
    "dvdrip",
    "dvd",
    "dvd5",
    "dvd9",
    "dvdscr",
    "hdcam",
    "hdts",
    "telesync",
    "screener",
    "pdtv",
    "sdtv",
    "tvrip",
    "vhsrip",
    // Plateformes.
    "nf",
    "amzn",
    "dsnp",
    "hmax",
    "atvp",
    "hulu",
    "pcok",
    "cr",
    "crav",
    "mubi",
    // Codecs.
    "x264",
    "x265",
    "h264",
    "h265",
    "hevc",
    "av1",
    "avc",
    "xvid",
    "divx",
    "vp9",
    "mpeg2",
    // Audio.
    "aac",
    "ac3",
    "eac3",
    "dts",
    "dts-hd",
    "dtshd",
    "dts-ma",
    "truehd",
    "atmos",
    "flac",
    "mp3",
    "opus",
    "ddp",
    "dd",
    "dd+",
    "lpcm",
    "pcm",
    "5.1",
    "7.1",
    "2.0",
    "1.0",
    // Langues.
    "french",
    "truefrench",
    "vff",
    "vfq",
    "vf",
    "vf2",
    "vfi",
    "vof",
    "vostfr",
    "vost",
    "multi",
    "multi-vf2",
    "subfrench",
    "english",
    "eng",
    "fre",
    "fra",
    "ita",
    "spa",
    "ger",
    "dual",
    "dubbed",
    "subbed", // Drapeaux de release.
    "internal",
    "proper",
    "repack",
    "rerip",
    "extended",
    "unrated",
    "uncut",
    "remastered",
    "directors",
    "director's",
    "dc",
    "custom",
    "limited",
    "readnfo",
    "nfofix",
    "hybrid",
    "complete",
    "integrale",
    "intégrale",
    "mkv",
    "mp4",
    "avi",
];

/// Préfixes audio suivis d'un nombre de canaux : « DDP5.1 », « AAC2.0 ».
const AUDIO_PREFIXES: [&str; 7] = ["ddp", "dd", "aac", "ac3", "eac3", "dts", "truehd"];

pub fn parse(raw: &str) -> Release {
    let mut out_not_video = not_video(raw);
    let all = tokens(&separators(raw));
    let tokens: Vec<&str> = all[site_len(&all)..].iter().map(String::as_str).collect();
    // Crochets compris : « [Win64 Multi Crack] ».
    out_not_video |= raw
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| NOT_VIDEO_WORDS.contains(&w));
    let mut out = Release {
        not_video: out_not_video,
        ..Release::default()
    };
    let mut title: Vec<&str> = Vec::new();
    let mut title_done = false;
    let mut i = 0;
    while i < tokens.len() {
        let tok = tokens[i];
        let low = tok.to_lowercase();
        let base = low.trim_matches(|c: char| c == '-' || c == ',');
        if let Some((season, episode)) = season_marker(base) {
            out.series = true;
            out.season = out.season.or(Some(season));
            out.episode = out.episode.or(episode);
            title_done = true;
        } else if matches!(base, "saison" | "season" | "series" | "temporada")
            && tokens
                .get(i + 1)
                .and_then(|n| n.parse::<u16>().ok())
                .is_some_and(|n| n < 200)
        {
            out.series = true;
            out.season = out.season.or(tokens[i + 1].parse().ok());
            title_done = true;
            i += 1;
        } else if is_year(base)
            && !title.is_empty()
            // « Blade Runner 2049 2017 » : la dernière année est la sortie.
            && !(!title_done
                && tokens
                    .get(i + 1)
                    .is_some_and(|n| is_year(n) && n < &base))
        {
            // Une année après le titre (jamais le premier mot : « 2001 »,
            // « 1917 » sont aussi des titres).
            if out.year.is_none() {
                out.year = base.parse().ok();
            }
            title_done = true;
        } else if !title_done
            && !title.is_empty()
            && matches!(base, "2.0" | "3.0" | "4.0")
            && tokens.get(i + 1).is_some_and(|n| is_year(n))
        {
            // « M3gan.2.0.2025 » : juste avant l'année, c'est un numéro de
            // suite, pas un nombre de canaux audio.
            title.push(tok);
        } else if let Some(prefix) = glued_complete(tok) {
            // « NCIS Los AngelesiNTEGRALE »
            if !title_done {
                title.push(prefix);
            }
            out.series = true;
            title_done = true;
        } else if is_signature(tok)
            || (is_noise(base) && !(title.is_empty() && is_plain_word(base)))
        {
            // Un mot technique en tête (« Opus », « Complete ») est le titre.
            if matches!(base, "complete" | "integrale" | "intégrale") {
                out.series = true;
            }
            title_done = true;
        } else if !title_done {
            title.push(tok);
        }
        i += 1;
    }
    // Groupe collé au dernier mot du titre : « Missionary-G11 ».
    if let Some(last) = title.last_mut() {
        if let Some((head, group)) = last.rsplit_once('-') {
            if !head.is_empty() && is_group(group) {
                *last = head;
            }
        }
    }
    while title
        .last()
        .is_some_and(|w| w.chars().all(|c| matches!(c, '-' | ':' | ',' | '+')))
    {
        title.pop();
    }
    out.title = title.join(" ");
    out
}

/// Logiciel, jeu, magazine ou album d'après l'extension du fichier.
fn not_video(raw: &str) -> bool {
    raw.rsplit_once('.')
        .is_some_and(|(_, ext)| NOT_VIDEO_EXT.contains(&ext.trim().to_ascii_lowercase().as_str()))
}

/// Noms sans espaces ni points : « love-in-the--time-of-civil-war-2014 »,
/// « Dexter---Resurrection---S01e03 » (tirets) ou « BattleshipPotemkin »
/// (majuscules) ; on remet des espaces entre les mots.
fn separators(raw: &str) -> String {
    let raw = raw.trim();
    // Extension finale retirée (« .mp4 », « .mkv »).
    let raw = match raw.rsplit_once('.') {
        Some((head, ext))
            if (2..=4).contains(&ext.len())
                && ext.chars().all(|c| c.is_ascii_alphanumeric())
                && !ext.chars().all(|c| c.is_ascii_digit()) =>
        {
            head
        }
        _ => raw,
    };
    let spaced = raw.contains(' ') || raw.matches('.').count() >= 2 || raw.contains('_');
    let mut out = raw.replace("---", " ").replace("--", " ");
    if !spaced && out.matches('-').count() >= 2 {
        out = out.replace('-', " ");
    }
    if !out.contains(' ') && !out.contains('.') && out.chars().all(char::is_alphanumeric) {
        let mut split = String::new();
        let mut prev_lower = false;
        for c in out.chars() {
            if c.is_uppercase() && prev_lower {
                split.push(' ');
            }
            prev_lower = c.is_lowercase();
            split.push(c);
        }
        out = split;
    }
    out
}

/// Découpe en mots : points, tirets bas et crochets deviennent des espaces.
/// Les blocs entre crochets (site, étiquettes) disparaissent. Le point d'un
/// nombre de canaux audio (« 5.1 ») est gardé.
fn tokens(raw: &str) -> Vec<String> {
    let mut cleaned = String::with_capacity(raw.len());
    let chars: Vec<char> = raw.chars().collect();
    let mut depth = 0;
    for (i, &c) in chars.iter().enumerate() {
        match c {
            '[' | '{' => depth += 1,
            ']' | '}' => {
                depth = (depth - 1).max(0);
                cleaned.push(' ');
            }
            _ if depth > 0 => {}
            '.' => {
                let digit = |j: usize| chars.get(j).is_some_and(|c| c.is_ascii_digit());
                // Un seul chiffre avant le point : « 2021.4K » est une année.
                let channels = i > 0
                    && digit(i - 1)
                    && (i < 2 || !digit(i - 2))
                    && digit(i + 1)
                    && !digit(i + 2);
                // « H.264 » reste collé pour être reconnu comme codec.
                let codec = i > 0
                    && matches!(chars[i - 1], 'h' | 'H')
                    && chars.get(i + 1) == Some(&'2')
                    && (i < 2 || !chars[i - 2].is_alphanumeric());
                if channels {
                    cleaned.push('.');
                } else if !codec {
                    cleaned.push(' ');
                }
            }
            '_' | '(' | ')' => cleaned.push(' '),
            _ => cleaned.push(c),
        }
    }
    cleaned.split_whitespace().map(str::to_owned).collect()
}

/// Nombre de mots de site en tête (« Torrent911 lol », « www site com - »).
fn site_len(tokens: &[String]) -> usize {
    let mut start = 0;
    let low = |i: usize| tokens.get(i).map(|t| t.to_lowercase()).unwrap_or_default();
    if low(0) == "www" {
        // « www.site.com - Titre »
        start = 1;
        while start < tokens.len().min(5) && !TLDS.contains(&low(start).as_str()) {
            start += 1;
        }
        start += 1;
    } else if SITES.contains(&low(0).as_str()) {
        start = 1;
        let next = tokens.get(1).map(String::as_str).unwrap_or_default();
        let tld_like = (2..=4).contains(&next.len())
            && next.chars().all(|c| c.is_ascii_lowercase())
            && tokens.len() > 2;
        if TLDS.contains(&low(1).as_str()) || tld_like {
            start = 2;
        }
    }
    while tokens
        .get(start)
        .is_some_and(|t| t.chars().all(|c| matches!(c, '-' | ':')))
    {
        start += 1;
    }
    start.min(tokens.len())
}

fn is_year(s: &str) -> bool {
    s.len() == 4 && s.parse::<u16>().is_ok_and(|y| (1880..=2100).contains(&y))
}

/// Signature collée de l'uploadeur : « byPhilou ».
fn is_signature(tok: &str) -> bool {
    tok.strip_prefix("by")
        .is_some_and(|rest| rest.len() >= 3 && rest.starts_with(|c: char| c.is_uppercase()))
}

/// Mot ordinaire (lettres seules) : peut être un titre même s'il sert aussi
/// de marque technique (« Opus », « Proper »).
fn is_plain_word(low: &str) -> bool {
    !low.is_empty() && low.chars().all(char::is_alphabetic)
}

fn is_noise(low: &str) -> bool {
    if NOISE.contains(&low) {
        return true;
    }
    // Source collée à la langue (« FRdvdrip ») ou signature (« byPhilou »).
    if ["dvdrip", "bdrip", "brrip", "webrip", "hdrip"]
        .iter()
        .any(|r| low.len() > r.len() && low.ends_with(r))
    {
        return true;
    }
    // « x264-GRP », « WEB-DL » déjà vus ; le groupe suit un tiret.
    if let Some((head, _)) = low.split_once('-') {
        if NOISE.contains(&head) && !head.is_empty() {
            return true;
        }
    }
    AUDIO_PREFIXES.iter().any(|p| {
        low.strip_prefix(p).is_some_and(|rest| {
            !rest.is_empty()
                && rest
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == '.' || c == '+')
        })
    })
}

/// « S01E02 », « s1e2 », « S01 », « S01E01E02 », « S01E01-E03 », « 1x02 ».
fn season_marker(low: &str) -> Option<(u16, Option<u16>)> {
    if let Some(rest) = low.strip_prefix('s') {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        if digits.is_empty() || digits.len() > 3 {
            return None;
        }
        let season = digits.parse().ok()?;
        let rest = &rest[digits.len()..];
        if rest.is_empty() {
            return Some((season, None));
        }
        let ep = rest.strip_prefix('e')?;
        let ep_digits: String = ep.chars().take_while(char::is_ascii_digit).collect();
        if ep_digits.is_empty() {
            return None;
        }
        let tail = &ep[ep_digits.len()..];
        let ok_tail = tail
            .chars()
            .all(|c| c.is_ascii_digit() || c == 'e' || c == '-');
        return ok_tail.then(|| (season, ep_digits.parse().ok()));
    }
    let (s, e) = low.split_once('x')?;
    let ok = |d: &str| !d.is_empty() && d.len() <= 3 && d.chars().all(|c| c.is_ascii_digit());
    (ok(s) && ok(e) && e.len() >= 2).then(|| (s.parse().unwrap_or(0), e.parse().ok()))
}

fn glued_complete(tok: &str) -> Option<&str> {
    let low = tok.to_lowercase();
    let cut = low.len().checked_sub("integrale".len())?;
    (cut > 0 && low.ends_with("integrale") && tok.is_char_boundary(cut)).then(|| &tok[..cut])
}

/// Nom de groupe de release : court, sans minuscule (« G11 », « GRP »).
fn is_group(s: &str) -> bool {
    (2..=12).contains(&s.len())
        && s.chars().all(|c| c.is_ascii_alphanumeric())
        && !s.chars().any(|c| c.is_ascii_lowercase())
        && s.chars().any(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(raw: &str) -> (String, Option<u16>) {
        let r = parse(raw);
        (r.title, r.year)
    }

    #[test]
    fn classic_movies() {
        let cases: &[(&str, &str, Option<u16>)] = &[
            (
                "22.Jump.Street.2014.1080p.FRENCH.x264",
                "22 Jump Street",
                Some(2014),
            ),
            ("22 Jump Street (2014)", "22 Jump Street", Some(2014)),
            (
                "2001 l'odyssée de l'espace",
                "2001 l'odyssée de l'espace",
                None,
            ),
            ("1917.2019.MULTi.1080p.BluRay.x264-LOST", "1917", Some(2019)),
            ("Nosferatu", "Nosferatu", None),
            (
                "Dune.Part.Two.2024.2160p.WEB-DL.DDP5.1.Atmos.DV.HDR.H.265-FLUX",
                "Dune Part Two",
                Some(2024),
            ),
            (
                "[YTS.MX] Oppenheimer (2023) [1080p] [BluRay]",
                "Oppenheimer",
                Some(2023),
            ),
            (
                "www.Torrent9.com - Le Dernier Duel 2021 FRENCH",
                "Le Dernier Duel",
                Some(2021),
            ),
            (
                "Blade.Runner.2049.2017.MULTi.TRUEFRENCH.2160p.HDR",
                "Blade Runner 2049",
                Some(2017),
            ),
            (
                "La.Petite.Derniere.2025.FRENCH.720p.WEB.H264-SLOT",
                "La Petite Derniere",
                Some(2025),
            ),
            (
                "Furiosa.A.Mad.Max.Saga.2024.VFF.1080p",
                "Furiosa A Mad Max Saga",
                Some(2024),
            ),
            ("The_Matrix_1999_REMASTERED_1080p", "The Matrix", Some(1999)),
            (
                "Alien.Romulus.2024.iNTERNAL.MULTi.VFQ.1080p.WEB.x265",
                "Alien Romulus",
                Some(2024),
            ),
            (
                "Gladiator.II.2024.PROPER.FRENCH.HDRip.XviD",
                "Gladiator II",
                Some(2024),
            ),
            (
                "Spider-Man.No.Way.Home.2021.EXTENDED.x264",
                "Spider-Man No Way Home",
                Some(2021),
            ),
            (
                "Mad Max Fury Road 2015 UNRATED VOSTFR AAC2.0",
                "Mad Max Fury Road",
                Some(2015),
            ),
            ("Amélie.2001.SUBFRENCH.DVDRip", "Amélie", Some(2001)),
            ("M3gan.2.0.2025.Multi.WEBRIP.mp4", "M3gan 2.0", Some(2025)),
            ("Film.2020.1080p.AAC.2.0.x264", "Film", Some(2020)),
            (
                "Le.Comte.de.Monte-Cristo.2024.FRENCH.1080p.WEB-DL.EAC3",
                "Le Comte de Monte-Cristo",
                Some(2024),
            ),
        ];
        for (raw, title, year) in cases {
            assert_eq!(t(raw), ((*title).to_owned(), *year), "{raw}");
        }
    }

    #[test]
    fn names_observed_on_the_pc() {
        let cases: [(&str, &str, Option<u16>); 3] = [
            ("Opus.2025.Multi.720P. WEBRIP.mkv", "Opus", Some(2025)),
            (
                "[ OxTorrent.nz ] Snake.Eyes.G.I.Joe.Origins.2021.4K.MULTi.TRUEFRENCH.2160p.HDR.WEB.AC3.x265-EXTREME.mkv",
                "Snake Eyes G I Joe Origins",
                Some(2021),
            ),
            (
                "[ OxTorrent.com ] Le.roi.scorpion.FRdvdrip.byPhilou.avi",
                "Le roi scorpion",
                None,
            ),
        ];
        for (raw, title, year) in cases {
            let r = parse(raw);
            assert_eq!((r.title.as_str(), r.year), (title, year), "{raw}");
        }
    }

    #[test]
    fn sites_first() {
        let cases: &[(&str, &str, Option<u16>)] = &[
            ("Torrent911 ps The Crow 2024", "The Crow", Some(2024)),
            (
                "Torrent911 in Le Comte de Monte-Cristo 2024",
                "Le Comte de Monte-Cristo",
                Some(2024),
            ),
            ("Torrent911 lol Corbeaux 2024", "Corbeaux", Some(2024)),
            (
                "Torrent911 gs Furiosa A Mad Max Saga",
                "Furiosa A Mad Max Saga",
                None,
            ),
            ("OxTorrent com FIFA 18", "FIFA 18", None),
            ("Torrent911 xyz Atlas", "Atlas", None),
        ];
        for (raw, title, year) in cases {
            assert_eq!(t(raw), ((*title).to_owned(), *year), "{raw}");
        }
    }

    #[test]
    fn series() {
        let cases: &[(&str, &str, Option<u16>, Option<u16>)] = &[
            ("Euphoria S03E07", "Euphoria", Some(3), Some(7)),
            ("Torrent911 lol Silo S02E06", "Silo", Some(2), Some(6)),
            (
                "The.Last.of.Us.S02E01.MULTi.1080p.WEB.H264",
                "The Last of Us",
                Some(2),
                Some(1),
            ),
            ("Mocro Maffia S02", "Mocro Maffia", Some(2), None),
            ("Grey's Anatomy S18", "Grey's Anatomy", Some(18), None),
            (
                "Torrent911 my The Penguin S01E07",
                "The Penguin",
                Some(1),
                Some(7),
            ),
            (
                "Power Book III Raising Kanan S04E08",
                "Power Book III Raising Kanan",
                Some(4),
                Some(8),
            ),
            ("Lupin.Saison.3.FRENCH.WEB-DL", "Lupin", Some(3), None),
            (
                "Breaking Bad Season 5 Complete 720p",
                "Breaking Bad",
                Some(5),
                None,
            ),
            ("Friends.1x02.FRENCH", "Friends", Some(1), Some(2)),
            (
                "Shogun.2024.S01E01E02.MULTi.2160p",
                "Shogun",
                Some(1),
                Some(1),
            ),
            ("Flashback S01E04 2025", "Flashback", Some(1), Some(4)),
        ];
        for (raw, title, season, episode) in cases {
            let r = parse(raw);
            assert!(r.series, "{raw}");
            assert_eq!(
                (r.title.as_str(), r.season, r.episode),
                (*title, *season, *episode),
                "{raw}"
            );
        }
        let r = parse("Shogun.2024.S01E01E02.MULTi.2160p");
        assert_eq!(r.year, Some(2024));
    }

    #[test]
    fn complete_collections() {
        for (raw, title) in [
            ("Torrent911 eu Lucifer COMPLETE", "Lucifer"),
            ("Succession iNTEGRALE", "Succession"),
            ("NCIS Los AngelesiNTEGRALE CUSTOM", "NCIS Los Angeles"),
            ("Kaamelott.Intégrale.FRENCH", "Kaamelott"),
        ] {
            let r = parse(raw);
            assert_eq!(r.title, title, "{raw}");
            assert!(r.series, "{raw}");
        }
    }

    #[test]
    fn no_series_by_mistake() {
        for raw in [
            "Seven.1995.1080p",
            "Sex.Education.2019",
            "Smoke 2025",
            "Spider-Man.No.Way.Home.2021",
            "X-Men 2000",
        ] {
            assert!(!parse(raw).series, "{raw}");
        }
        assert_eq!(t("X-Men 2000"), ("X-Men".into(), Some(2000)));
        assert_eq!(
            t("Snoop Dogg, Dr Dre - Missionary-G11").0,
            "Snoop Dogg, Dr Dre - Missionary"
        );
    }

    #[test]
    fn names_without_spaces() {
        let cases: &[(&str, &str, Option<u16>)] = &[
            (
                "love-in-the--time-of-civil-war-2014",
                "love in the time of civil war",
                Some(2014),
            ),
            ("BattleshipPotemkin", "Battleship Potemkin", None),
            ("ElephantsDream", "Elephants Dream", None),
            (
                "les-envahisseurs-larry-cohen-1967-1968",
                "les envahisseurs larry cohen",
                Some(1967),
            ),
            (
                "The.Amateur.2025.Multi.Vf2.720P.-WEBRIP.mkv",
                "The Amateur",
                Some(2025),
            ),
            (
                "L.Ame.Ideale.2025.VFF.720P. WEBRIP.mkv",
                "L Ame Ideale",
                Some(2025),
            ),
        ];
        for (raw, title, year) in cases {
            assert_eq!(t(raw), ((*title).to_owned(), *year), "{raw}");
        }
        let r = parse("Dexter---Resurrection---S01e03---French---Backseat-Driver-WEBRIP.mp4");
        assert_eq!(
            (r.title.as_str(), r.season, r.episode),
            ("Dexter Resurrection", Some(1), Some(3))
        );
        let r = parse("Your.Friends.and.Neighbors.S02E09.FRENCH.WEBRip.x264.mp4");
        assert_eq!(
            (r.title.as_str(), r.series),
            ("Your Friends and Neighbors", true)
        );
    }

    #[test]
    fn not_videos() {
        for raw in [
            "Que Choisir Santé.N.207.Septembre.2025.pdf",
            "[ Torrent911.com ] MiCROSOFT WiNDOWS 11 PRO v10.0.22000.318.iso",
            "[ Torrent911.com ] Call_Of_Duty_4_Crackfix_And_Keygen-Razor1911",
            "[ Torrent911.tv ] Antidote 11 v3 [Win64 Multi Crack]",
            "[ OxTorrent.com ] Streets of Rage 4 [FitGirl Repack]",
            "lemonde060326.pdf",
            "[ Torrent911.bz ] WinToHDD 6.3 Win x64 Multi Préactivé",
            "[ Torrent911.gs ] Pinball.FX.DLC.Unlocker-Mephisto",
            "FRANCE.GALL.DISCOGRAPHIE.(1963.2018).2026.WEB.FLAC.[16BITS.44.1KHZ]-EICHBAUM",
            "rune-the.elder.scrolls.iv.oblivion.remastered.iso",
            "Mireille Mathieu - Mon credo (Best Of)-G11",
            "Jul - Album gratuit, vol. 8-G11",
            "tour_du_monde_en_80_jours_librivox",
            "Newlook.Octobre.2006.French.Scan.eBooKSCaN",
            "[ Torrent911.io ] Cities.Skylines.II.UE.RePack.by.Chovka",
        ] {
            assert!(parse(raw).not_video, "{raw}");
        }
        for raw in [
            "One.Battle.After.Another.2025.MULTi.TRUEFRENCH.2160p.HDR.DV.WEB-DL.Dolby.Atmos.H265-Slay3R.mkv",
            "Gladiator.II.2024.PROPER.REPACK.FRENCH.1080p",
            "The.Recruit.S02.FRENCH.WEBRip.x264",
        ] {
            assert!(!parse(raw).not_video, "{raw}");
        }
    }
}
