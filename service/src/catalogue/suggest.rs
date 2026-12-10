//! "Did you mean...?": when a search finds nothing, the title
//! of the catalogue closest to what was typed.
//!
//! Titles are compared in a simple form: lowercase, without
//! accents, and digits read as letters in a word that mixes
//! both ("M3GAN" → "megan"). Each typed word must resemble a word of the
//! title (a few letters of difference at most).

use unicode_normalization::UnicodeNormalization;

/// Comparable form of a text: lowercase words, without accents, and
/// "3" read as "e" (etc.) in words that mix letters and digits.
pub fn plain(text: &str) -> String {
    let folded: String = text
        .nfd()
        .filter(|c| !unicode_normalization::char::is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            '@' => 'a',
            '$' => 's',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded
        .split_whitespace()
        .map(|word| {
            let mixed =
                word.chars().any(char::is_alphabetic) && word.chars().any(|c| c.is_ascii_digit());
            if !mixed {
                return word.to_owned();
            }
            word.chars()
                .map(|c| match c {
                    '0' => 'o',
                    '1' => 'i',
                    '3' => 'e',
                    '4' => 'a',
                    '5' => 's',
                    '7' => 't',
                    '8' => 'b',
                    c => c,
                })
                .collect()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The title closest to the search, if close enough.
pub fn best<'a>(query: &str, titles: impl Iterator<Item = &'a str>) -> Option<String> {
    let wanted: Vec<String> = plain(query)
        .split(' ')
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
    if wanted.is_empty() || wanted.iter().all(|w| w.len() < 2) {
        return None;
    }
    let mut found: Option<(f64, &str)> = None;
    for title in titles {
        let words: Vec<String> = plain(title).split(' ').map(str::to_owned).collect();
        let Some(score) = score(&wanted, &words) else {
            continue;
        };
        let better = match found {
            None => true,
            Some((s, t)) => score > s || (score == s && title.len() < t.len()),
        };
        if better {
            found = Some((score, title));
        }
    }
    found.map(|(_, t)| t.to_owned())
}

/// Average of the similarities of each typed word with the best word of the
/// title; `None` if a word resembles nothing.
fn score(wanted: &[String], words: &[String]) -> Option<f64> {
    let mut total = 0.0;
    let mut counted = 0;
    // A digit or a single letter ("2.0") does not discriminate: the
    // catalogue title may not have it ("M3GAN" for "M3GAN 2.0").
    for w in wanted.iter().filter(|w| w.chars().count() > 1) {
        counted += 1;
        let best = words
            .iter()
            .map(|t| word_similarity(w, t))
            .fold(0.0, f64::max);
        if best < 0.6 {
            return None;
        }
        total += best;
    }
    (counted > 0).then(|| total / counted as f64)
}

/// Hyphenated words written as one block ("Spider-Man" → "spiderman"),
/// added to the title in the index: they are often typed that way.
pub fn joined(title: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    for chunk in
        title.split(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | '(' | ')' | '[' | ']'))
    {
        let parts: Vec<&str> = chunk.split('-').collect();
        if parts.len() > 1 && parts.iter().all(|p| p.chars().any(char::is_alphabetic)) {
            let word = plain(&parts.concat()).replace(' ', "");
            if !out.contains(&word) {
                out.push(word);
            }
        }
    }
    out.join(" ")
}

/// 1.0 for two identical words; a word start counts almost as much.
fn word_similarity(typed: &str, word: &str) -> f64 {
    if typed == word {
        return 1.0;
    }
    if typed.len() >= 3 && word.starts_with(typed) {
        return 0.95;
    }
    let longest = typed.chars().count().max(word.chars().count()) as f64;
    1.0 - distance(typed, word) as f64 / longest
}

/// Levenshtein distance (letters added, removed or changed).
fn distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (above + 1)
                .min(row[j] + 1)
                .min(diagonal + usize::from(ca != cb));
            diagonal = above;
        }
    }
    row[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digits_read_as_letters() {
        assert_eq!(plain("M3GAN 2.0"), "megan 2 0");
        assert_eq!(plain("Blade Runner 2049"), "blade runner 2049");
        assert_eq!(plain("Amélie"), "amelie");
    }

    #[test]
    fn suggests_the_close_title() {
        let titles = ["M3GAN 2.0", "Megalopolis", "Le Mans 66", "Amélie Poulain"];
        assert_eq!(
            best("Megane 2.0", titles.into_iter()).as_deref(),
            Some("M3GAN 2.0")
        );
        assert_eq!(
            best("amelie poulin", titles.into_iter()).as_deref(),
            Some("Amélie Poulain")
        );
        assert_eq!(best("zzzz", titles.into_iter()), None);
        // The title does not have the typed "2.0".
        assert_eq!(
            best("megane 2.0", ["M3GAN", "Matrix"].into_iter()).as_deref(),
            Some("M3GAN")
        );
    }

    #[test]
    fn hyphenated_words_in_one_block() {
        assert_eq!(joined("Spider-Man: No Way Home"), "spiderman");
        assert_eq!(
            joined("Spider-Man.Brand.New.Day.2026.WEB-DL.H265"),
            "spiderman webdl"
        );
        assert_eq!(
            joined("Jean-Pierre et Marie-Claire"),
            "jeanpierre marieclaire"
        );
        assert_eq!(joined("2001 - l'odyssée 1-2"), "");
    }
}
