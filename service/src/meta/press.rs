//! Documents : la presse (« Le Monde du 27.05.2026.pdf », « Auto.Plus.N.1935
//! .3.Octobre.2025.pdf »). Le nom du titre de presse est retrouvé, puis
//! cherché sur Wikidata : logo, éditeur et présentation du journal. L'année
//! est celle du numéro (dans le nom), jamais celle de la fondation.

use super::wikidata::{self, Kind};
use super::{Client, Info};

const KIND: Kind = Kind {
    source: "wikidata",
    // Périodique, journal, magazine, quotidien, hebdomadaire.
    classes: &["Q1002697", "Q11032", "Q41298", "Q1110794", "Q1153191"],
    reject: &[],
    props: &[],
    words: &[
        "journal",
        "quotidien",
        "hebdomadaire",
        "mensuel",
        "bimestriel",
        "trimestriel",
        "magazine",
        "revue",
        "périodique",
        "newspaper",
        "weekly",
        "monthly",
        "periodical",
    ],
    creator: ("P123", "editeur"),
    min_similarity: 0.8,
};

/// Noms collés des fichiers (« lemonde120326.pdf »).
const GLUED: &[(&str, &str)] = &[
    ("lemonde", "Le Monde"),
    ("lequipe", "L'Équipe"),
    ("leparisien", "Le Parisien"),
    ("lefigaro", "Le Figaro"),
    ("liberation", "Libération"),
];

const MONTHS: &[&str] = &[
    "janvier",
    "février",
    "fevrier",
    "mars",
    "avril",
    "mai",
    "juin",
    "juillet",
    "août",
    "aout",
    "septembre",
    "octobre",
    "novembre",
    "décembre",
    "decembre",
    "january",
    "february",
    "march",
    "april",
    "may",
    "june",
    "july",
    "august",
    "september",
    "october",
    "november",
    "december",
];

/// Mots où s'arrête le nom du journal.
const STOP: &[&str] = &[
    "du",
    "n",
    "n°",
    "no",
    "hs",
    "hors",
    "hors-série",
    "année",
    "annee",
    "special",
    "spécial",
    "lundi",
    "mardi",
    "mercredi",
    "jeudi",
    "vendredi",
    "samedi",
    "dimanche",
    "french",
    "pdf",
    "fr",
    "-",
    "•",
    "+",
];

pub async fn lookup(client: &Client, raw: &str) -> anyhow::Result<Vec<Info>> {
    let Some(name) = publication(raw) else {
        return Ok(Vec::new());
    };
    // « Le Journal du Dimanche » : le nom va parfois au-delà du « du ».
    let mut names = Vec::new();
    if let Some(longer) = before_date(raw).filter(|l| l.len() > name.len() && l.starts_with(&name))
    {
        names.push(longer);
    }
    names.push(name);
    let found = wikidata::find(client, &names, &KIND).await?;
    Ok(found.into_iter().collect())
}

/// L'année de fondation du journal ne vaut pas pour un numéro.
pub fn with_issue_year(mut infos: Vec<Info>, raw: &str) -> Vec<Info> {
    for info in &mut infos {
        info.year = issue_year(raw);
    }
    infos
}

/// Nom du journal, ou rien pour un lot (« Pack Journaux… ») ou un nom trop
/// court pour être sûr.
pub fn publication(raw: &str) -> Option<String> {
    let mut s = raw.replace("&amp;", "&").replace('’', "'");
    if let Some(rest) = s.trim_start().strip_prefix('[') {
        if let Some((_, after)) = rest.split_once(']') {
            s = after.to_owned();
        }
    }
    let lower = s.to_lowercase();
    if lower.contains("pack") || lower.matches('-').count() >= 3 && !lower.contains(" - ") {
        return None;
    }
    if let Some(i) = lower.rfind(".pdf") {
        s.truncate(i);
    }
    let spaced: String = s
        .chars()
        .map(|c| if matches!(c, '.' | '_') { ' ' } else { c })
        .collect();
    let mut kept: Vec<String> = Vec::new();
    for word in spaced.split_whitespace() {
        let lower = word.to_lowercase();
        let digits = word.chars().any(|c| c.is_ascii_digit());
        // « 60 Millions de Consommateurs » : un nombre en tête fait partie du nom.
        if !kept.is_empty()
            && (digits || STOP.contains(&lower.as_str()) || MONTHS.contains(&lower.as_str()))
        {
            break;
        }
        if kept.is_empty() && digits && word.chars().any(char::is_alphabetic) {
            // « lemonde120326 », « lequipe_230922 ».
            let head: String = word.chars().take_while(|c| !c.is_ascii_digit()).collect();
            let head = head.to_lowercase();
            return GLUED
                .iter()
                .find(|(g, _)| *g == head)
                .map(|(_, n)| (*n).to_owned());
        }
        kept.push(word.to_owned());
    }
    let name = kept.join(" ");
    let glued = name.to_lowercase();
    if let Some((_, n)) = GLUED.iter().find(|(g, _)| *g == glued) {
        return Some((*n).to_owned());
    }
    (name.chars().filter(|c| c.is_alphanumeric()).count() >= 3).then_some(name)
}

/// Le nom jusqu'au premier nombre (« Le Journal du Dimanche - 5 Avril »).
fn before_date(raw: &str) -> Option<String> {
    let name = publication(raw)?;
    let lower = raw.to_lowercase().replace('’', "'");
    let start = lower.find(&name.to_lowercase())?;
    let rest = &raw.replace('’', "'")[start..];
    let cut = rest
        .find(|c: char| c.is_ascii_digit() || matches!(c, '-' | '•' | '.' | '_' | '['))
        .unwrap_or(rest.len());
    let words: Vec<&str> = rest[..cut].split_whitespace().collect();
    // Sans mois ni « du » en fin ; un jour de la semaine peut faire partie
    // du nom (« Le Journal du Dimanche ») : Wikidata tranchera.
    let mut words = words;
    while let Some(last) = words.last() {
        let l = last.to_lowercase();
        if matches!(l.as_str(), "du" | "de" | "le" | "n" | "n°" | "no")
            || MONTHS.contains(&l.as_str())
        {
            words.pop();
        } else {
            break;
        }
    }
    let longer = words.join(" ");
    (!longer.is_empty()).then_some(longer)
}

/// Année du numéro : « 2026 » dans « Le Monde du 27.05.2026 ».
fn issue_year(raw: &str) -> Option<u16> {
    raw.split(|c: char| !c.is_ascii_digit())
        .filter(|w| w.len() == 4)
        .filter_map(|w| w.parse::<u16>().ok())
        .find(|y| (1900..=2100).contains(y))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_name() {
        let cases = [
            ("L’equipe du Dimanche 26 Avril 2026.pdf", "L'equipe"),
            (
                "[ Torrent911.rs ] Le Particulier Vie Pratique - Juillet-Août 2024.pdf",
                "Le Particulier Vie Pratique",
            ),
            ("Maxi.France.N.2039.24.Novembre.2025.pdf", "Maxi France"),
            ("Le.Monde.24997.15.Mai.2025.FRENCH.PDF-KLY", "Le Monde"),
            ("Auto.Plus.N.1935.3.Octobre.2025.pdf", "Auto Plus"),
            ("lemonde120326.pdf", "Le Monde"),
            ("[ Torrent911.cc ] lequipe_230922.pdf", "L'Équipe"),
            (
                "Windows.&amp;.Internet.Pratique.N.169.Janvier-Février.2026.pdf",
                "Windows & Internet Pratique",
            ),
            (
                "60.Millions.de.Consommateurs.N.620.Janvier.2026.pdf",
                "60 Millions de Consommateurs",
            ),
            ("Que Choisir - Hors-Série - Juillet 2026.pdf", "Que Choisir"),
            (
                "Courrier.International.1842.19.Février.2026.pdf",
                "Courrier International",
            ),
            ("Mediapart.10.Mai.2026.FR.[PDF]-M3uh", "Mediapart"),
            ("L'Équipe - 24 Novembre 2026.pdf", "L'Équipe"),
            (
                "Le Canard enchaîné - 2026-02-18 - N°5493, 18 Février 2026.pdf",
                "Le Canard enchaîné",
            ),
        ];
        for (raw, want) in cases {
            assert_eq!(publication(raw).as_deref(), Some(want), "{raw}");
        }
        assert_eq!(
            publication("[ Torrent911.io ] Pack Journaux 20 10 2023"),
            None
        );
        assert_eq!(
            publication("[ Torrent911.cx ] Le Parisien-L'équipe-Libération-Les Echos-Le Figaro du 19 01 2024"),
            None
        );
        assert_eq!(issue_year("Le Monde du 27.05.2026.pdf"), Some(2026));
        assert_eq!(
            before_date("Le Journal du Dimanche - 5 Avril 2026.pdf").as_deref(),
            Some("Le Journal du Dimanche")
        );
        assert_eq!(
            before_date("Le Monde du 27.05.2026.pdf").as_deref(),
            Some("Le Monde")
        );
        assert_eq!(issue_year("lemonde120326.pdf"), None);
    }
}
