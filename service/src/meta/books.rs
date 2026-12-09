//! Livres : Google Books (résumés et couvertures des éditions françaises),
//! puis Open Library (sans clé), puis Wikipédia par Wikidata pour le
//! résumé des œuvres connues (classiques surtout).

use serde_json::Value;

use super::chain::Chain;
use super::pace::Pace;
use super::wikidata::{self, Kind};
use super::{clean, google_books, similarity, words, Client, Info};

const LITERARY: Kind = Kind {
    source: "wikidata",
    // Œuvre littéraire, livre, roman, œuvre écrite, nouvelle, poème, essai.
    classes: &[
        "Q7725634",
        "Q571",
        "Q8261",
        "Q47461344",
        "Q49084",
        "Q5185279",
        "Q35760",
    ],
    reject: &[],
    props: &[],
    words: &[
        "roman",
        "livre",
        "essai",
        "recueil",
        "novel",
        "book",
        "essay",
        "poème",
        "poem",
        "ouvrage",
        "nouvelle de",
        "bande dessinée",
        "manga",
        "comic",
        "traité",
        "treatise",
        "œuvre littéraire",
        "literary work",
    ],
    creator: ("P50", "auteur"),
    min_similarity: 0.8,
};

const SEARCH: &str = "https://openlibrary.org/search.json";
const COVERS: &str = "https://covers.openlibrary.org/b/id";
/// Open Library demande de rester raisonnable : une requête par seconde.
pub static PACE: Pace = Pace::new(1000);

/// Titre à chercher pour un nom de fichier de livre.
pub fn query(raw: &str) -> String {
    clean(&book_name(&archive_name(raw))).title
}

pub async fn lookup(
    client: &Client,
    google_key: Option<&str>,
    raw: &str,
) -> anyhow::Result<Vec<Info>> {
    let title = query(raw);
    if title.is_empty() {
        return Ok(Vec::new());
    }
    let mut chain = Chain::new(true);
    chain.add(
        google_books::lookup(client, google_key, &title).await,
        false,
    );
    if !chain.done() {
        chain.add(open_library(client, &title).await, true);
    }
    if !chain.done() && wikidata::PACE.open() {
        // Sous le titre officiel trouvé, sinon sous le nom du fichier.
        let names: Vec<String> = chain
            .title()
            .map(str::to_owned)
            .into_iter()
            .chain([title.clone()])
            .collect();
        chain.add(wikidata::find(client, &names, &LITERARY).await, false);
    }
    chain.finish()
}

async fn open_library(client: &Client, title: &str) -> anyhow::Result<Option<Info>> {
    PACE.wait().await;
    let json = PACE.record(
        client
            .json_or_none(client.http.get(SEARCH).query(&[
                ("q", title),
                ("limit", "10"),
                ("lang", "fr"),
                (
                    "fields",
                    "key,title,subtitle,author_name,first_publish_year,cover_i,subject",
                ),
            ]))
            .await,
    )?;
    let Some(mut info) = json.and_then(|json| best(&json, title)) else {
        return Ok(None);
    };
    // Le résumé est sur la page de l'œuvre.
    PACE.wait().await;
    if let Ok(work) = client
        .json(
            client
                .http
                .get(format!("https://openlibrary.org{}.json", info.id.1)),
        )
        .await
    {
        info.overview = match &work["description"] {
            Value::String(s) => s.clone(),
            other => other["value"].as_str().unwrap_or_default().to_owned(),
        };
    }
    Ok(Some(info))
}

/// Identifiant Archive.org d'un livre audio (« trois_mousquetaires_0810_librivox ») :
/// des mots séparés par des « _ », un numéro et la mention LibriVox.
fn archive_name(raw: &str) -> String {
    if raw.contains(' ') || !raw.contains('_') {
        return raw.to_owned();
    }
    raw.split('_')
        .filter(|w| {
            !w.is_empty()
                && !w.eq_ignore_ascii_case("librivox")
                && !w.bytes().all(|b| b.is_ascii_digit())
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Nom de fichier d'un livre sans ce qui gêne la recherche : site de
/// diffusion, extension, groupe (« -G11DF3 »), mentions entre parenthèses.
fn book_name(raw: &str) -> String {
    let mut s = raw.replace("&amp;", "&").replace('_', " ");
    if let Some(rest) = s.trim_start().strip_prefix('[') {
        if let Some((_, after)) = rest.split_once(']') {
            s = after.to_owned();
        }
    }
    for ext in [".epub", ".pdf", ".mobi", ".azw3", ".cbr", ".cbz", "ePub"] {
        if let Some(i) = s.to_lowercase().rfind(&ext.to_lowercase()) {
            if i + ext.len() >= s.trim_end().len() {
                s.truncate(i);
            }
        }
    }
    for group in ["-G11DF3", "-G11"] {
        s = s.replace(group, "");
    }
    let mut depth = 0u32;
    let s: String = s
        .chars()
        .map(|c| match c {
            '(' => {
                depth += 1;
                ' '
            }
            ')' => {
                depth = depth.saturating_sub(1);
                ' '
            }
            _ if depth > 0 => ' ',
            c => c,
        })
        .collect();
    gutenberg(&s.split_whitespace().collect::<Vec<_>>().join(" "))
}

/// Titres du Projet Gutenberg : « Account Of Egypt, An -- Volume 1 »,
/// « Jill the reckless / by P. G. Wodehouse », « Siddhartha 8-bit text ».
fn gutenberg(title: &str) -> String {
    let mut t = title.replace("8-bit text", "");
    for cut in [" -- ", " / ", "; "] {
        if let Some(i) = t.find(cut) {
            t.truncate(i);
        }
    }
    let t = t.trim().trim_end_matches(',').trim();
    for article in ["The", "An", "A"] {
        if let Some(head) = t.strip_suffix(&format!(", {article}")) {
            return format!("{article} {head}");
        }
    }
    t.to_owned()
}

/// Le livre trouvé correspond au nom : même titre, ou titre et auteur tous
/// deux présents dans le nom (« Psychopompe - Amélie Nothomb »). Les tomes
/// s'écrivent de plusieurs façons (« T01 », « Tome 1 », « Vol. 1 ») : on les
/// ramène tous au simple numéro avant de comparer.
pub fn matches(query: &str, found: &str, authors: &[&str]) -> bool {
    let (query, found) = (tomes(query), tomes(found));
    if similarity(&query, &found) >= 0.7 {
        return true;
    }
    let q = words(&query);
    let within = |text: &str| {
        let w = words(text);
        !w.is_empty() && w.iter().all(|x| q.contains(x))
    };
    within(&found) && authors.iter().any(|a| words(a).len() >= 2 && within(a))
}

/// « Blacksad T01 », « Blacksad - Tome 1 », « Blacksad Vol. 01 » → « Blacksad 1 ».
fn tomes(text: &str) -> String {
    let mut out = Vec::new();
    for word in text.split_whitespace() {
        let lower = word.to_lowercase();
        let lower = lower.trim_matches(|c: char| !c.is_alphanumeric());
        if matches!(lower, "tome" | "vol" | "volume" | "t" | "livre" | "book") {
            continue;
        }
        let digits = lower
            .strip_prefix('t')
            .or_else(|| lower.strip_prefix("vol"))
            .filter(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit()))
            .unwrap_or(lower);
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            out.push(digits.trim_start_matches('0').to_owned());
        } else {
            out.push(word.to_owned());
        }
    }
    out.join(" ")
}

fn best(json: &Value, title: &str) -> Option<Info> {
    json["docs"].as_array()?.iter().find_map(|d| {
        let found = d["title"].as_str()?;
        let authors: Vec<&str> = d["author_name"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let with_sub = match d["subtitle"].as_str() {
            Some(sub) => format!("{found} {sub}"),
            None => found.to_owned(),
        };
        if !matches(title, found, &authors) && !matches(title, &with_sub, &authors) {
            return None;
        }
        let key = d["key"].as_str()?;
        if !key.starts_with("/works/") {
            return None;
        }
        Some(Info {
            id: ("openlibrary", key.to_owned()),
            title: found.to_owned(),
            year: d["first_publish_year"]
                .as_u64()
                .and_then(|y| u16::try_from(y).ok()),
            genres: d["subject"]
                .as_array()
                .map(|s| {
                    s.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .take(4)
                        .collect()
                })
                .unwrap_or_default(),
            creator: d["author_name"][0]
                .as_str()
                .map(|a| ("auteur", a.to_owned())),
            image_url: d["cover_i"].as_u64().map(|c| format!("{COVERS}/{c}-M.jpg")),
            ..Info::default()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_org_name() {
        assert_eq!(
            archive_name("trois_mousquetaires_0810_librivox"),
            "trois mousquetaires"
        );
        assert_eq!(
            archive_name("tour_du_monde_en_80_jours_librivox"),
            "tour du monde en jours"
        );
        assert_eq!(archive_name("Le Petit Prince"), "Le Petit Prince");
    }

    #[test]
    fn picks_the_book() {
        let json: Value = serde_json::from_str(
            r#"{"docs":[
                {"key":"/works/OL1W","title":"Guide d'Astérix","cover_i":1},
                {"key":"/works/OL2W","title":"Astérix le Gaulois","author_name":["René Goscinny"],
                 "first_publish_year":1961,"cover_i":42,"subject":["Comics"]}
            ]}"#,
        )
        .unwrap();
        let info = best(&json, "Asterix le Gaulois").unwrap();
        assert_eq!(info.id.1, "/works/OL2W");
        assert_eq!(info.year, Some(1961));
        assert_eq!(info.creator, Some(("auteur", "René Goscinny".into())));
        assert_eq!(
            info.image_url.as_deref(),
            Some("https://covers.openlibrary.org/b/id/42-M.jpg")
        );
    }

    #[test]
    fn gutenberg_titles() {
        assert_eq!(gutenberg("Account Of Egypt, An"), "An Account Of Egypt");
        assert_eq!(
            gutenberg("Writings Of Abraham Lincoln, The -- Volume 5"),
            "The Writings Of Abraham Lincoln"
        );
        assert_eq!(
            gutenberg("Jill the reckless / by P. G. Wodehouse"),
            "Jill the reckless"
        );
        assert_eq!(
            gutenberg("Little Rivers; a book of essays in profitable idleness"),
            "Little Rivers"
        );
        assert_eq!(
            book_name("Siddhartha: eine indische Dichtung 8-bit text (with accented letters)"),
            "Siddhartha: eine indische Dichtung"
        );
    }

    #[test]
    fn volumes_written_differently() {
        assert_eq!(
            tomes("Blacksad T01 Quelque part"),
            "Blacksad 1 Quelque part"
        );
        assert_eq!(
            tomes("Blacksad - Tome 1 - Quelque part"),
            "Blacksad - 1 - Quelque part"
        );
        assert!(matches(
            "Blacksad T01 Quelque part entre les ombres",
            "Blacksad - Tome 1 - Quelque part entre les ombres",
            &[]
        ));
        assert!(!matches("Blacksad T02", "Blacksad - Tome 1", &[]));
    }

    #[test]
    fn title_and_author_in_the_name() {
        let json: Value = serde_json::from_str(
            r#"{"docs":[{"key":"/works/OL9W","title":"Psychopompe",
                 "author_name":["Amélie Nothomb"]}]}"#,
        )
        .unwrap();
        let name = clean(&book_name(
            "[ Torrent911.io ] Psychopompe - Amélie Nothomb.epub",
        ))
        .title;
        assert_eq!(name, "Psychopompe - Amélie Nothomb");
        assert_eq!(best(&json, &name).unwrap().id.1, "/works/OL9W");
        // Titre seul présent, sans l'auteur : refusé.
        assert!(best(&json, "Psychopompe et autres textes de Durand").is_none());
        assert_eq!(
            book_name("[ Torrent911.ms ] Bonnes postures (2022)_ePub"),
            "Bonnes postures"
        );
        assert_eq!(
            book_name("Mots français-Gilbert Laporte-G11DF3.epub"),
            "Mots français-Gilbert Laporte"
        );
    }
}
