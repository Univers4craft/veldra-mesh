//! Archive.org (Internet Archive) : films, séries, concerts, livres et livres
//! audio du domaine public ou sous licence libre. Chaque œuvre y a un torrent
//! officiel, seedé par Archive.org lui-même : les fiches créées ici se
//! téléchargent donc pour de vrai.

use std::collections::BTreeMap;

use serde_json::Value;
use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION, MAX_DESCRIPTION};

use super::text::{clean_html, clip, encode, list, now, small_image, text};

const SEARCH: &str = "https://archive.org/advancedsearch.php";
const FIELDS: [&str; 12] = [
    "identifier",
    "title",
    "year",
    "creator",
    "description",
    "subject",
    "runtime",
    "language",
    "licenseurl",
    "btih",
    "item_size",
    "mediatype",
];
const TRACKERS: [&str; 2] = [
    "http://bt1.archive.org:6969/announce",
    "http://bt2.archive.org:6969/announce",
];

/// Une collection d'Archive.org à importer.
pub struct Collection {
    pub id: String,
    pub category: Category,
    pub tags: Vec<String>,
    pub min_bytes: u64,
    pub rows: u32,
}

impl Collection {
    fn new(id: &str, category: Category, tags: &[&str], min_bytes: u64, rows: u32) -> Self {
        Self {
            id: id.into(),
            category,
            tags: tags.iter().map(|t| (*t).into()).collect(),
            min_bytes,
            rows,
        }
    }

    /// Collection ajoutée par l'utilisateur dans les réglages.
    pub fn custom(id: &str, category: Category) -> Self {
        Self::new(id, category, &[], 0, 200)
    }
}

/// Collections importées quand la source « Archive.org » est active.
pub fn builtin() -> Vec<Collection> {
    vec![
        Collection::new("feature_films", Category::Film, &[], 100_000_000, 300),
        Collection::new(
            "animationandcartoons",
            Category::Film,
            &["animation"],
            20_000_000,
            100,
        ),
        Collection::new(
            "classic_tv",
            Category::Series,
            &["télévision"],
            50_000_000,
            100,
        ),
        Collection::new(
            "prelinger",
            Category::Film,
            &["documentaire"],
            20_000_000,
            80,
        ),
        Collection::new("etree", Category::Music, &["concert"], 20_000_000, 120),
        Collection::new(
            "librivoxaudio",
            Category::Book,
            &["livre audio"],
            5_000_000,
            80,
        ),
        Collection::new("gutenberg", Category::Book, &[], 100_000, 150),
    ]
}

pub fn body_from(doc: &Value, source: &Collection, publisher: &str) -> Option<ListingBody> {
    let id = text(&doc["identifier"])?;
    let btih = text(&doc["btih"]).filter(|h| super::is_btih(h))?;
    let title = clip(&text(&doc["title"])?, 200);
    let year = text(&doc["year"]).and_then(|y| y.get(..4)?.parse::<u16>().ok());
    let creator = text(&doc["creator"]);
    let subjects = list(&doc["subject"]);

    let mut details = BTreeMap::new();
    let who = match source.category {
        Category::Music => "artiste",
        Category::Book => "auteur",
        _ => "realisation",
    };
    if let Some(c) = &creator {
        details.insert(who.to_owned(), clip(c, 120));
    }
    if let Some(r) = text(&doc["runtime"]).filter(|_| who != "auteur") {
        details.insert("duree".to_owned(), clip(&r, 40));
    }
    if let Some(l) = text(&doc["language"]) {
        details.insert("langues".to_owned(), clip(&l, 60));
    }
    if !subjects.is_empty() && source.category != Category::Book {
        details.insert(
            "genres".to_owned(),
            clip(
                &subjects
                    .iter()
                    .take(3)
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", "),
                120,
            ),
        );
    }

    let mut tags = source.tags.clone();
    tags.extend(subjects.iter().take(6).map(|s| clip(&s.to_lowercase(), 40)));
    tags.push("archive.org".into());
    if looks_adult(&title, &subjects) {
        tags.push("adulte".into());
    }

    Some(ListingBody {
        version: FORMAT_VERSION,
        category: source.category,
        title: title.clone(),
        year,
        description: clip(
            &clean_html(&text(&doc["description"]).unwrap_or_default()),
            MAX_DESCRIPTION.min(2_000),
        ),
        tags,
        details,
        external_ids: BTreeMap::from([("archive_org".to_owned(), id.clone())]),
        size_bytes: doc["item_size"].as_u64().unwrap_or(0),
        magnet: Some(magnet(&btih, &title, &id)),
        image_hex: None,
        licence: licence(text(&doc["licenseurl"]).as_deref()),
        publisher: publisher.to_owned(),
        publisher_name: "Archive.org".into(),
        published_at: now(),
    })
}

pub async fn search(client: &reqwest::Client, source: &Collection) -> anyhow::Result<Vec<Value>> {
    let query = format!(
        "collection:({}) AND year:[1880 TO 2100] AND item_size:[{} TO 1000000000000]",
        encode_query(&source.id),
        source.min_bytes
    );
    let mut url = format!(
        "{SEARCH}?q={}&rows={}&page=1&output=json&sort%5B%5D=downloads+desc",
        encode(&query),
        source.rows
    );
    for f in FIELDS {
        url.push_str(&format!("&fl%5B%5D={f}"));
    }
    let raw = client
        .get(url)
        .send()
        .await?
        .error_for_status()?
        .bytes()
        .await?;
    let json: Value = serde_json::from_slice(&raw)?;
    Ok(json["response"]["docs"]
        .as_array()
        .cloned()
        .unwrap_or_default())
}

/// Vignette d'Archive.org, gardée seulement si c'est une vraie image légère.
pub async fn thumbnail(client: &reqwest::Client, id: &str) -> Option<String> {
    let url = format!("https://archive.org/services/img/{}", encode(id));
    let bytes = client
        .get(url)
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .bytes()
        .await
        .ok()?;
    small_image(&bytes)
}

/// Lien magnet avec les trackers d'Archive.org et, en `xs`, l'adresse du
/// fichier .torrent officiel (qui contient aussi les sources web).
fn magnet(btih: &str, title: &str, id: &str) -> String {
    let torrent = format!("https://archive.org/download/{id}/{id}_archive.torrent");
    let trackers: Vec<String> = TRACKERS.iter().map(|t| (*t).to_owned()).collect();
    super::magnet(btih, title, &trackers, Some(&torrent))
}

/// Identifiant de collection : déjà limité à `[A-Za-z0-9_.-]` par les
/// réglages ; on l'échappe quand même pour la syntaxe de recherche.
fn encode_query(id: &str) -> String {
    id.chars()
        .filter(|c| c.is_ascii_alphanumeric() || "_-.".contains(*c))
        .collect()
}

fn licence(url: Option<&str>) -> String {
    match url {
        Some(u) if u.contains("publicdomain") => "Domaine public".into(),
        Some(u) if u.contains("creativecommons.org/licenses/") => {
            let kind = u
                .split("/licenses/")
                .nth(1)
                .unwrap_or("")
                .split('/')
                .next()
                .unwrap_or("");
            format!("Creative Commons {}", kind.to_uppercase())
        }
        Some(u) => clip(u, 120),
        None => "Domaine public ou libre (selon Archive.org)".into(),
    }
}

fn looks_adult(title: &str, subjects: &[String]) -> bool {
    const WORDS: [&str; 7] = [
        "sex",
        "erotic",
        "érot",
        "nudi",
        "porn",
        "stag film",
        "burlesque",
    ];
    let hay = format!("{} {}", title, subjects.join(" ")).to_lowercase();
    WORDS.iter().any(|w| hay.contains(w))
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use serde_json::json;

    fn doc() -> Value {
        json!({
            "identifier": "night_of_the_living_dead", "title": "Night of the Living Dead",
            "year": "1968", "creator": ["George A. Romero"], "runtime": "95 min",
            "description": "<p>Zombies &amp; <b>horreur</b></p>", "subject": "horror; zombies",
            "btih": "ABCDEF0123456789ABCDEF0123456789ABCDEF01", "item_size": 2_000_000_000u64,
            "licenseurl": "http://creativecommons.org/publicdomain/mark/1.0/"
        })
    }

    pub fn sample(publisher: &str) -> ListingBody {
        body_from(&doc(), &builtin()[0], publisher).unwrap()
    }

    #[test]
    fn listing_from_an_archive_response() {
        let body = sample("00");
        assert_eq!(body.year, Some(1968));
        assert_eq!(body.description, "Zombies & horreur");
        assert_eq!(body.details["realisation"], "George A. Romero");
        assert_eq!(body.licence, "Domaine public");
        let m = body.magnet.clone().unwrap();
        assert!(
            m.starts_with("magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef01&dn=Night")
        );
        assert!(m.contains("&xs=https%3A%2F%2Farchive.org%2Fdownload%2F"));
    }

    #[test]
    fn ignores_incomplete_responses() {
        let c = &builtin()[0];
        assert!(body_from(&json!({"identifier": "x", "title": "X"}), c, "00").is_none());
        assert!(body_from(&json!({"identifier": "x", "btih": "zz"}), c, "00").is_none());
    }

    #[test]
    fn spots_adult_titles() {
        assert!(looks_adult("Sex Madness", &[]));
        assert!(!looks_adult("His Girl Friday", &["comedy".into()]));
    }
}
