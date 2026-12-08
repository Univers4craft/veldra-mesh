//! « Vouliez-vous dire… ? » : quand une recherche ne trouve rien, le titre
//! du catalogue le plus proche de ce qui a été tapé.
//!
//! Les titres sont comparés sous une forme simple : minuscules, sans
//! accents, et chiffres lus comme des lettres dans un mot qui mélange les
//! deux (« M3GAN » → « megan »). Chaque mot tapé doit ressembler à un mot du
//! titre (quelques lettres de différence au plus).

use unicode_normalization::UnicodeNormalization;

/// Forme comparable d'un texte : mots en minuscules, sans accents, et
/// « 3 » lu « e » (etc.) dans les mots qui mêlent lettres et chiffres.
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

/// Le titre le plus proche de la recherche, s'il est assez proche.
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

/// Moyenne des ressemblances de chaque mot tapé avec le meilleur mot du
/// titre ; `None` si un mot ne ressemble à rien.
fn score(wanted: &[String], words: &[String]) -> Option<f64> {
    let mut total = 0.0;
    let mut counted = 0;
    // Un chiffre ou une lettre seule (« 2.0 ») ne départage rien : le
    // titre du catalogue n'en a peut-être pas (« M3GAN » pour « M3GAN 2.0 »).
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

/// Mots à trait d'union écrits d'un bloc (« Spider-Man » → « spiderman »),
/// ajoutés au titre dans l'index : on les tape souvent ainsi.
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

/// 1.0 pour deux mots identiques ; un début de mot compte presque autant.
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

/// Distance de Levenshtein (lettres ajoutées, retirées ou changées).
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
    fn chiffres_lus_comme_des_lettres() {
        assert_eq!(plain("M3GAN 2.0"), "megan 2 0");
        assert_eq!(plain("Blade Runner 2049"), "blade runner 2049");
        assert_eq!(plain("Amélie"), "amelie");
    }

    #[test]
    fn propose_le_titre_proche() {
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
        // Le titre n'a pas le « 2.0 » tapé.
        assert_eq!(
            best("megane 2.0", ["M3GAN", "Matrix"].into_iter()).as_deref(),
            Some("M3GAN")
        );
    }

    #[test]
    fn mots_a_trait_d_union_d_un_bloc() {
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
