//! Noms de jeux tels qu'on les trouve dans les torrents
//! (« Star.Trek.Bridge.Crew-CODEX », « Naruto Shippuden Ultimate Ninja
//! Storm 4 (v1.07 + 5 DLCs, MULTi10) [FitGirl Repack] ») ramenés au titre
//! du jeu, et comparaison de titres qui tolère « II » / « 2 ».

/// Groupes et équipes de repack, reconnus en fin de nom ou seuls.
const GROUPS: &[&str] = &[
    "codex",
    "plaza",
    "skidrow",
    "reloaded",
    "fitgirl",
    "dodi",
    "elamigos",
    "tenoke",
    "rune",
    "flt",
    "fairlight",
    "cpy",
    "razor1911",
    "razor",
    "hoodlum",
    "prophet",
    "darksiders",
    "empress",
    "gog",
    "steamrip",
    "kaos",
    "xatab",
    "goldberg",
    "ali213",
    "3dm",
    "tinyiso",
    "simplex",
    "doge",
    "hi2u",
    "chronos",
    "postmortem",
    "vitality",
    "skidrowcodex",
    "igg",
    "ova",
    "repack",
    "repacks",
    "mephisto",
    "steampunks",
    "mbc",
    "clc",
    "toed",
    "chovka",
    "p2p",
    "ryujinx",
    "yuzu",
    "dopeman",
    "torrent911",
    "oxtorrent",
    "venom",
    "brews",
    "notag",
    "unlimited",
    "duplex",
    "puls3",
    "bobdule",
];

/// Mots après lesquels on ne lit plus le titre (version, langues, plateforme…).
const STOP: &[&str] = &[
    "update",
    "nsp",
    "xci",
    "nsz",
    "superxci",
    "supernsp",
    "nsw",
    "switch",
    "eur",
    "eu",
    "usa",
    "ps4",
    "ps5",
    "repack",
    "repacked",
    "multi",
    "dlc",
    "dlcs",
    "incl",
    "including",
    "crack",
    "cracked",
    "crackfix",
    "keygen",
    "portable",
    "proper",
    "steam",
    "gog",
    "pc",
    "win",
    "win32",
    "win64",
    "windows",
    "x64",
    "x86",
    "iso",
    "setup",
    "installer",
    "macos",
    "mac",
    "linux",
    "fr",
    "french",
    "eng",
    "english",
    "vf",
    "vostfr",
    "multilang",
    "multilanguage",
    "bonus",
    "ost",
    "soundtrack",
    "rip",
    "+",
    "unlocked",
    "preinstalled",
    "torrent",
];

/// Mots d'édition retirés pour un second essai (« Deluxe Edition »…).
const EDITION: &[&str] = &[
    "deluxe",
    "gold",
    "goty",
    "complete",
    "definitive",
    "ultimate",
    "premium",
    "digital",
    "collectors",
    "collector",
    "enhanced",
    "remastered",
    "anniversary",
    "special",
    "standard",
    "edition",
    "game",
    "of",
    "the",
    "year",
    "bundle",
    "pack",
    "director's",
    "directors",
    "cut",
];

/// Marques de jeux qu'on ne trouve pas dans un nom de logiciel : consoles,
/// formats de cartouche, équipes de crack et de repack de jeux.
const GAME_MARKS: &[&str] = &[
    "ps3", "ps4", "ps5", "psn", "xenia", "nsp", "xci", "nsw", "xbox", "xatab", "fitgirl",
    "elamigos", "dodi", "codex", "mephisto", "duplex", "puls3", "plaza", "skidrow", "tenoke",
    "empress", "chovka", "razor", "goldberg", "steamrip", "superxci", "supernsp",
];

/// Le nom est celui d'un jeu, même publié comme logiciel.
pub fn looks_like_game(raw: &str) -> bool {
    raw.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            GAME_MARKS.contains(&w)
                || w.strip_prefix("cusa")
                    .is_some_and(|d| d.len() >= 4 && d.bytes().all(|b| b.is_ascii_digit()))
        })
}

/// Titres à chercher, du plus précis au plus large, sans doublon.
pub fn candidates(raw: &str) -> Vec<String> {
    let title = title(raw);
    let mut out = vec![title.clone()];
    // Sans les mots d'édition en fin de titre.
    let words: Vec<&str> = title.split_whitespace().collect();
    let keep = words.len()
        - words
            .iter()
            .rev()
            .take_while(|w| EDITION.contains(&fold(w).as_str()))
            .count();
    if keep >= 1 {
        out.push(words[..keep].join(" "));
    }
    // Sans le sous-titre après « - » quand il reste un vrai titre.
    if let Some((head, _)) = title.split_once(" - ") {
        if head.split_whitespace().count() >= 3 {
            out.push(head.trim().to_owned());
        }
    }
    out.retain(|t| !t.trim().is_empty());
    out.dedup();
    out
}

/// Titre du jeu lu dans un nom de torrent.
pub fn title(raw: &str) -> String {
    let mut text = without_brackets(raw).replace('_', " ");
    // « TEKKEN.8-Mephisto.iso » : points en guise d'espaces (une fois le
    // « [ Torrent911.cx ] » de tête retiré).
    let text_trimmed = text.trim();
    if !text_trimmed.contains(' ')
        || text_trimmed.matches('.').count() > text_trimmed.matches(' ').count()
    {
        text = text.replace('.', " ");
    }
    let text = letter_dots(&text);
    let mut words: Vec<&str> = text.split_whitespace().collect();
    // « rune-silent hill f », « PC GTA… » : groupe ou plateforme en tête.
    if let Some(first) = words.first().copied() {
        if let Some((_, rest)) = first.split_once('-').filter(|(g, _)| is_group(g)) {
            words[0] = rest;
        } else if words.len() > 1 && (is_group(first) || fold(first) == "pc") {
            words.remove(0);
        }
    }
    let ends = |word: &str| {
        let low = fold(word);
        let bare = low.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
        STOP.contains(&bare.as_str()) || is_group(&bare) || is_version(&bare) || is_multi(&bare)
    };
    let mut kept = Vec::new();
    for (i, &whole) in words.iter().enumerate() {
        if whole.is_empty() {
            continue;
        }
        // « Crew-CODEX » : groupe collé au mot ; la suite n'est plus le titre.
        let glued = whole
            .rsplit_once('-')
            .filter(|(_, group)| is_group(group))
            .map(|(head, _)| head);
        let word = glued.unwrap_or(whole);
        // « FRENCH-Mephisto », « v1.30-Mephisto » : le mot collé finit aussi le titre.
        if !kept.is_empty() && (ends(word) || word.starts_with("-.")) {
            break;
        }
        // « Build » finit le titre seulement devant un numéro (« Build 1547 »),
        // pas dans « SteamWorld Build ».
        if !kept.is_empty() && fold(word) == "build" {
            let next = words.get(i + 1).map(|w| fold(w)).unwrap_or_default();
            if next.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                break;
            }
        }
        let bare = fold(word);
        let bare = bare.trim_matches(|c: char| !c.is_alphanumeric());
        if i > 0 && is_year(bare) {
            continue;
        }
        kept.push(word);
        if glued.is_some() {
            break;
        }
    }
    kept.join(" ")
        .trim_matches(|c: char| c == '-' || c == ':' || c == ',' || c.is_whitespace())
        .to_owned()
}

/// Mots comparables : minuscules, chiffres romains II à X en chiffres.
pub fn normalized(title: &str) -> String {
    title
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .map(|w| match fold(w).as_str() {
            "ii" => "2".to_owned(),
            "iii" => "3".to_owned(),
            "iv" => "4".to_owned(),
            "v" => "5".to_owned(),
            "vi" => "6".to_owned(),
            "vii" => "7".to_owned(),
            "viii" => "8".to_owned(),
            "ix" => "9".to_owned(),
            "x" => "10".to_owned(),
            other => other.replace('\'', ""),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// « Tomodachi.Life.Living.The.Dream » : un point entre deux lettres sépare
/// des mots (les numéros de version, eux, gardent leurs points).
fn letter_dots(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| {
            let around = i > 0
                && chars[i - 1].is_alphabetic()
                && chars.get(i + 1).is_some_and(|n| n.is_alphabetic());
            if c == '.' && around {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn without_brackets(raw: &str) -> String {
    let mut depth = 0u32;
    raw.chars()
        .filter_map(|c| match c {
            '[' | '(' | '{' => {
                depth += 1;
                None
            }
            ']' | ')' | '}' => {
                depth = depth.saturating_sub(1);
                Some(' ')
            }
            c if depth == 0 => Some(c),
            _ => None,
        })
        .collect()
}

fn fold(word: &str) -> String {
    word.to_lowercase()
}

fn is_group(word: &str) -> bool {
    GROUPS.contains(&fold(word).as_str())
}

/// « v1.07 », « v1 », « 1.0.3 », « b12345 ».
fn is_version(word: &str) -> bool {
    let digits = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.');
    word.strip_prefix('v').is_some_and(digits)
        || (word.contains('.') && digits(word))
        || word
            .strip_prefix('b')
            .is_some_and(|s| s.len() >= 4 && digits(s))
}

/// « multi10 », « multi5 ».
fn is_multi(word: &str) -> bool {
    word.strip_prefix("multi")
        .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()))
}

fn is_year(word: &str) -> bool {
    word.len() == 4
        && word
            .parse::<u16>()
            .is_ok_and(|y| (1970..=2035).contains(&y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_a_game_published_as_software() {
        assert!(looks_like_game(
            "[ Torrent911.me ] Hogwarts Legacy CUSA12771 v1.03 (Fix 5.05 &amp; 6.72+) + DLC Pack"
        ));
        assert!(looks_like_game(
            "[ Torrent911.com ] RIDERS.REPUBLIC.Incl.Update.v1.05.PS4-UNLiMiTED"
        ));
        assert!(looks_like_game(
            "[ Torrent911.com ] Red.Dead.Redemption.FR.Xenia-CLC"
        ));
        assert!(looks_like_game(
            "[ OxTorrent.cc ] Red Dead Redemption 2 by xatab"
        ));
        assert!(!looks_like_game(
            "[ Torrent911.ws ] Advanced SystemCare Ultimate 16.1.0.16 Win x64 Multi + Crack"
        ));
        assert!(!looks_like_game("Topaz Video AI v7.0.0 x64"));
    }

    #[test]
    fn torrent_names() {
        let cases = [
            ("Star.Trek.Bridge.Crew-CODEX", "Star Trek Bridge Crew"),
            ("Star Trek Online [FitGirl Repack]", "Star Trek Online"),
            (
                "Naruto Shippuden Ultimate Ninja Storm 4 (v1.07 + 5 DLCs, MULTi10) [FitGirl Repack]",
                "Naruto Shippuden Ultimate Ninja Storm 4",
            ),
            (
                "NARUTO.SHIPPUDEN.Ultimate.Ninja.STORM.Revolution-RELOADED",
                "NARUTO SHIPPUDEN Ultimate Ninja STORM Revolution",
            ),
            ("Star Trek Resurgence v1.0.3 GOG", "Star Trek Resurgence"),
            ("Star_Trek_Prodigy_Supernova_MULTi11-ElAmigos", "Star Trek Prodigy Supernova"),
            ("Star Trek: Armada II [Repack]", "Star Trek: Armada II"),
            ("Star Trek - Voyager Elite Force (2000) PC", "Star Trek - Voyager Elite Force"),
            (
                "Naruto Shippuden Ultimate Ninja Storm Trilogy-DODI Repack",
                "Naruto Shippuden Ultimate Ninja Storm Trilogy",
            ),
            ("Spider-Man Remastered", "Spider-Man Remastered"),
            ("2064 Read Only Memories", "2064 Read Only Memories"),
            ("[ Torrent911.cx ] TEKKEN.8-Mephisto.iso", "TEKKEN 8"),
            ("[ Torrent911.cx ] Days.Gone.v1.07.FRENCH-Mephisto", "Days Gone"),
            ("Company of Heroes 3-Mephisto", "Company of Heroes 3"),
            ("Hollow Knight Silksong-Mephisto", "Hollow Knight Silksong"),
            ("rune-silent.hill.f.iso", "silent hill f"),
            (
                "DEATH STRANDING 2 ON THE BEACH FRENCH-Mephisto",
                "DEATH STRANDING 2 ON THE BEACH",
            ),
            ("REANIMAL v354342-Mephisto", "REANIMAL"),
            ("Dragon Ball Xenoverse 2 v1.30-Mephisto", "Dragon Ball Xenoverse 2"),
            (
                "PC_GTA San Andreas -Ultimate- (read nfo)-.direct.play.-ToeD",
                "GTA San Andreas -Ultimate",
            ),
            (
                "STALKER 2 Heart of Chornobyl-Mephisto",
                "STALKER 2 Heart of Chornobyl",
            ),
        ];
        for (raw, want) in cases {
            assert_eq!(title(raw), want, "{raw}");
        }
    }

    #[test]
    fn successive_attempts() {
        assert_eq!(
            candidates("Cyberpunk 2077 Ultimate Edition [FitGirl Repack]"),
            ["Cyberpunk 2077 Ultimate Edition", "Cyberpunk 2077"]
        );
        assert_eq!(
            candidates("Naruto Shippuden Ultimate Ninja Storm 4 - Road To Boruto [PC]"),
            [
                "Naruto Shippuden Ultimate Ninja Storm 4 - Road To Boruto",
                "Naruto Shippuden Ultimate Ninja Storm 4"
            ]
        );
    }

    #[test]
    fn edition_and_group_glued() {
        assert_eq!(
            candidates("Sekiro.Shadows.Die.Twice.GOTY.Edition-Mephisto"),
            [
                "Sekiro Shadows Die Twice GOTY Edition",
                "Sekiro Shadows Die Twice"
            ]
        );
    }

    #[test]
    fn roman_numerals() {
        assert_eq!(
            normalized("Star Trek: Armada II"),
            normalized("Star Trek Armada 2")
        );
        assert_eq!(normalized("Assassin's Creed"), "assassins creed");
    }
}
