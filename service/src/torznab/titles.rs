//! Autres façons d'écrire le titre demandé par Prowlarr, Radarr ou Sonarr,
//! essayées quand la question telle quelle trouve peu de fiches :
//!
//! - variantes locales : chiffres romains ↔ arabes (« Frozen II » ↔
//!   « Frozen 2 »), sans les petits mots (« The », « La », « and »…) ;
//! - titres de l'œuvre sur TMDB (si une clé est rangée dans Réglages › Clés
//!   API) : titre français, anglais, original et titres alternatifs, trouvés
//!   par l'identifiant TMDB ou IMDb joint, ou par une recherche du titre.
//!   « La Reine des Neiges 2 » donne ainsi « Frozen II ».

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::tmdb::{normalize, Tmdb};

/// Titres d'une œuvre gardés au plus.
const MAX_TITLES: usize = 8;
/// Réponses de TMDB gardées en mémoire, et combien de temps.
const CACHE_MAX: usize = 500;
const CACHE_TTL: Duration = Duration::from_secs(24 * 3600);
/// Pays dont les titres alternatifs comptent (catalogue surtout français
/// et anglais).
const COUNTRIES: [&str; 6] = ["FR", "BE", "CA", "CH", "US", "GB"];
const LANGUAGES: [&str; 2] = ["fr", "en"];

const ROMAN: [&str; 9] = ["II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
/// Petits mots qu'un titre peut omettre ou placer ailleurs.
const SMALL: [&str; 14] = [
    "the", "a", "an", "le", "la", "les", "l", "un", "une", "and", "et", "of", "de", "des",
];

/// Variantes locales de la question, sans elle-même ni doublon.
pub fn variants(text: &str) -> Vec<String> {
    let loose = without_small_words(text);
    let mut out: Vec<String> = Vec::new();
    for v in [
        numeral_variant(text),
        loose.clone(),
        loose.as_deref().and_then(numeral_variant),
    ]
    .into_iter()
    .flatten()
    {
        push_unique(&mut out, text, v);
    }
    out
}

/// Chiffres romains et arabes échangés (« Frozen II » ↔ « Frozen 2 ») ;
/// rien s'il n'y a aucun nombre de 2 à 10 dans la question.
pub fn numeral_variant(text: &str) -> Option<String> {
    let mut changed = false;
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            let up = w.to_ascii_uppercase();
            if let Some(i) = ROMAN.iter().position(|r| *r == up) {
                changed = true;
                (i + 2).to_string()
            } else if let Some(n) = w.parse::<usize>().ok().filter(|n| (2..=10).contains(n)) {
                changed = true;
                ROMAN[n - 2].to_owned()
            } else {
                w.to_owned()
            }
        })
        .collect();
    changed.then(|| words.join(" "))
}

/// La question sans ponctuation ni petits mots (« The Lord of the Rings: »
/// → « Lord Rings ») ; rien si elle ne change pas ou ne garde aucun mot.
fn without_small_words(text: &str) -> Option<String> {
    let all: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let kept: Vec<&str> = all
        .iter()
        .copied()
        .filter(|w| !SMALL.contains(&w.to_lowercase().as_str()))
        .collect();
    (!kept.is_empty() && kept.len() < all.len()).then(|| kept.join(" "))
}

/// Forme de comparaison de deux titres : accents, ponctuation, petits mots
/// et chiffres romains n'y comptent plus.
pub fn same_title(a: &str, b: &str) -> bool {
    let key = |s: &str| -> String {
        normalize(s)
            .split_whitespace()
            .map(
                |w| match ROMAN.iter().position(|r| r.eq_ignore_ascii_case(w)) {
                    Some(i) => (i + 2).to_string(),
                    None => w.to_owned(),
                },
            )
            .collect::<Vec<_>>()
            .join(" ")
    };
    let (a, b) = (key(a), key(b));
    !a.is_empty() && a == b
}

fn push_unique(out: &mut Vec<String>, asked: &str, v: String) {
    let v = v.trim().to_owned();
    if !v.is_empty()
        && !v.eq_ignore_ascii_case(asked.trim())
        && !out.iter().any(|o| o.eq_ignore_ascii_case(&v))
    {
        out.push(v);
    }
}

/// Ce qu'on sait de l'œuvre demandée.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Media {
    Movie,
    Tv,
    /// `t=search` : film ou série.
    Any,
}

/// Ce que TMDB peut chercher.
pub struct Lookup<'a> {
    pub media: Media,
    pub tmdb: Option<u64>,
    /// « tt0133093 ».
    pub imdb: Option<&'a str>,
    pub text: &'a str,
    pub year: Option<u16>,
}

/// Titres de l'œuvre sur TMDB, autres que la question. Vide sans clé TMDB,
/// sans réponse sûre, ou si TMDB ne répond pas.
pub fn tmdb_titles(look: &Lookup) -> Vec<String> {
    let key = format!(
        "{:?}|{:?}|{:?}|{}|{:?}",
        look.media,
        look.tmdb,
        look.imdb,
        look.text.to_lowercase(),
        look.year
    );
    if let Some(hit) = cache().lock().ok().and_then(|c| {
        c.get(&key)
            .filter(|(at, _)| at.elapsed() < CACHE_TTL)
            .map(|(_, v)| v.clone())
    }) {
        return hit;
    }
    let Some(found) = fetch(look) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for t in found {
        push_unique(&mut out, look.text, t);
    }
    out.truncate(MAX_TITLES);
    if let Ok(mut c) = cache().lock() {
        if c.len() >= CACHE_MAX {
            c.retain(|_, (at, _)| at.elapsed() < CACHE_TTL);
            if c.len() >= CACHE_MAX {
                c.clear();
            }
        }
        c.insert(key, (Instant::now(), out.clone()));
    }
    out
}

type Cache = Mutex<HashMap<String, (Instant, Vec<String>)>>;

fn cache() -> &'static Cache {
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    CACHE.get_or_init(Default::default)
}

/// `None` : TMDB injoignable ou sans clé (rien n'est gardé en mémoire).
fn fetch(look: &Lookup) -> Option<Vec<String>> {
    // Les tests ne touchent ni au trousseau ni au réseau.
    if cfg!(test) {
        return None;
    }
    let tmdb = Tmdb::from_keychain()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .ok()?;
    rt.block_on(async {
        let (kind, id) = match (look.media, look.tmdb, look.imdb) {
            (Media::Tv, Some(id), _) => ("tv", id),
            (_, Some(id), _) => ("movie", id),
            (_, None, Some(imdb)) => {
                let found = tmdb
                    .get(&format!("/find/{imdb}"), "external_source=imdb_id")
                    .await
                    .ok()?;
                match from_find(&found, look.media) {
                    Some(hit) => hit,
                    None => return Some(Vec::new()),
                }
            }
            (_, None, None) if !look.text.trim().is_empty() => {
                let path = match look.media {
                    Media::Movie => "/search/movie",
                    Media::Tv => "/search/tv",
                    Media::Any => "/search/multi",
                };
                let mut query = url::form_urlencoded::Serializer::new(String::new());
                query.append_pair("query", look.text.trim());
                query.append_pair("language", "fr-FR");
                if let (Some(y), Media::Movie) = (look.year, look.media) {
                    query.append_pair("year", &y.to_string());
                }
                let found = tmdb.get(path, &query.finish()).await.ok()?;
                match pick(&found, look.media, look.text) {
                    Some(hit) => hit,
                    None => return Some(Vec::new()),
                }
            }
            _ => return Some(Vec::new()),
        };
        let details = tmdb
            .get(
                &format!("/{kind}/{id}"),
                "language=en-US&append_to_response=translations,alternative_titles",
            )
            .await
            .ok()?;
        Some(titles_of(&details))
    })
}

/// Résultat de `/find` (IMDb → TMDB).
fn from_find(v: &Value, media: Media) -> Option<(&'static str, u64)> {
    let movie = v["movie_results"][0]["id"].as_u64().map(|id| ("movie", id));
    let tv = v["tv_results"][0]["id"].as_u64().map(|id| ("tv", id));
    match media {
        Media::Tv => tv.or(movie),
        _ => movie.or(tv),
    }
}

/// Premier résultat d'une recherche TMDB dont un titre est bien celui
/// demandé (accents, ponctuation, petits mots et chiffres romains mis à
/// part) : pas d'œuvre au hasard.
fn pick(v: &Value, media: Media, asked: &str) -> Option<(&'static str, u64)> {
    v["results"].as_array()?.iter().take(10).find_map(|r| {
        let kind = match (media, r["media_type"].as_str()) {
            (Media::Movie, _) => "movie",
            (Media::Tv, _) => "tv",
            (Media::Any, Some("movie")) => "movie",
            (Media::Any, Some("tv")) => "tv",
            _ => return None,
        };
        let names = ["title", "original_title", "name", "original_name"];
        names
            .iter()
            .filter_map(|n| r[*n].as_str())
            .any(|t| same_title(t, asked))
            .then(|| Some((kind, r["id"].as_u64()?)))
            .flatten()
    })
}

/// Titres d'une fiche TMDB (`/movie/{id}` ou `/tv/{id}` avec
/// `translations,alternative_titles`) : anglais, original, traductions
/// française et anglaise, titres alternatifs des pays retenus.
fn titles_of(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut add = |t: Option<&str>| {
        if let Some(t) = t.map(str::trim).filter(|t| !t.is_empty()) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(t)) {
                out.push(t.to_owned());
            }
        }
    };
    add(v["title"].as_str().or(v["name"].as_str()));
    add(v["original_title"].as_str().or(v["original_name"].as_str()));
    for tr in v["translations"]["translations"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if LANGUAGES.contains(&tr["iso_639_1"].as_str().unwrap_or_default()) {
            add(tr["data"]["title"].as_str().or(tr["data"]["name"].as_str()));
        }
    }
    let alt = &v["alternative_titles"];
    for a in alt["titles"]
        .as_array()
        .or(alt["results"].as_array())
        .into_iter()
        .flatten()
    {
        if COUNTRIES.contains(&a["iso_3166_1"].as_str().unwrap_or_default()) {
            add(a["title"].as_str());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn chiffres_romains() {
        assert_eq!(numeral_variant("Frozen II").as_deref(), Some("Frozen 2"));
        assert_eq!(numeral_variant("frozen 2").as_deref(), Some("frozen II"));
        assert_eq!(numeral_variant("Rocky iv").as_deref(), Some("Rocky 4"));
        assert_eq!(numeral_variant("Dune"), None);
        assert_eq!(numeral_variant("Apollo 13"), None);
        assert_eq!(numeral_variant("I am Legend"), None);
    }

    #[test]
    fn variantes_locales() {
        assert_eq!(
            variants("The Lord of the Rings: The Two Towers"),
            vec!["Lord Rings Two Towers"]
        );
        assert_eq!(
            variants("La Reine des Neiges II"),
            vec!["La Reine des Neiges 2", "Reine Neiges II", "Reine Neiges 2"]
        );
        assert_eq!(variants("Fast & Furious"), Vec::<String>::new());
        assert_eq!(variants("Dune"), Vec::<String>::new());
        assert_eq!(variants("Les Misérables"), vec!["Misérables"]);
    }

    #[test]
    fn meme_titre() {
        assert!(same_title(
            "La Reine des neiges II",
            "la reine des neiges 2"
        ));
        assert!(same_title("Amélie", "Amelie"));
        assert!(same_title(
            "Spider-Man: No Way Home",
            "Spider Man No Way Home"
        ));
        assert!(same_title("The Matrix", "Matrix"));
        assert!(!same_title("Frozen", "Frozen 2"));
        assert!(!same_title("", ""));
    }

    #[test]
    fn choisit_le_bon_resultat() {
        let found = json!({ "results": [
            { "media_type": "person", "id": 1, "name": "La Reine des Neiges 2" },
            { "media_type": "movie", "id": 913579, "title": "Frozen 2: Santa", "original_title": "Frozen 2: Santa" },
            { "media_type": "movie", "id": 330457, "title": "La Reine des neiges II", "original_title": "Frozen II" },
        ]});
        assert_eq!(
            pick(&found, Media::Any, "La Reine des Neiges 2"),
            Some(("movie", 330457))
        );
        assert_eq!(pick(&found, Media::Any, "Elsa"), None);
        let find = json!({ "movie_results": [{ "id": 603 }], "tv_results": [] });
        assert_eq!(from_find(&find, Media::Movie), Some(("movie", 603)));
    }

    #[test]
    fn titres_d_une_oeuvre() {
        let details = json!({
            "title": "Frozen II",
            "original_title": "Frozen II",
            "translations": { "translations": [
                { "iso_639_1": "fr", "data": { "title": "La Reine des neiges II" } },
                { "iso_639_1": "de", "data": { "title": "Die Eiskönigin II" } },
                { "iso_639_1": "en", "data": { "title": "" } },
            ]},
            "alternative_titles": { "titles": [
                { "iso_3166_1": "US", "title": "Frozen 2" },
                { "iso_3166_1": "JP", "title": "アナと雪の女王2" },
            ]},
        });
        assert_eq!(
            titles_of(&details),
            vec!["Frozen II", "La Reine des neiges II", "Frozen 2"]
        );
        let tv = json!({
            "name": "The Office",
            "original_name": "The Office",
            "translations": { "translations": [
                { "iso_639_1": "fr", "data": { "name": "The Office" } },
            ]},
            "alternative_titles": { "results": [
                { "iso_3166_1": "FR", "title": "The Office (US)" },
            ]},
        });
        assert_eq!(titles_of(&tv), vec!["The Office", "The Office (US)"]);
    }
}
