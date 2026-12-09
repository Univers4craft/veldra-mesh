//! Questions Torznab (`t=search`, `tvsearch`, `movie`…) traduites en
//! recherches du catalogue.

use std::collections::HashSet;

use veldra_core::fiche::Category;

use super::Context;
use crate::catalogue::{SearchQuery, TorznabRow, PAGE_MAX};

/// Résultats par défaut et au plus dans une réponse.
pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 100;
/// Pages du catalogue lues au plus pour une question (filtres de saison,
/// d'épisode ou de catégorie appliqués après la recherche).
const MAX_PAGES: u32 = 6;
/// Moins de résultats que ça : la question part chez les autres Veldra.
const FEW: usize = 5;
/// Longueur maximale d'une question.
const MAX_QUERY: usize = 200;

/// Paramètres d'une demande Torznab.
#[derive(Debug, Default, PartialEq)]
pub struct Ask {
    pub t: String,
    pub apikey: String,
    pub q: String,
    /// Catégories Torznab demandées (vide : toutes).
    pub cat: Vec<u32>,
    pub season: Option<u16>,
    pub ep: Option<u16>,
    pub tmdbid: Option<u64>,
    /// Identifiants que les fiches ne portent pas (IMDb, TVDB…) : sans
    /// autre critère, la recherche ne trouve rien plutôt que n'importe quoi.
    pub other_id: bool,
    pub offset: u32,
    pub limit: u32,
}

impl Ask {
    pub fn parse(query: &str) -> Self {
        let mut ask = Ask {
            limit: DEFAULT_LIMIT,
            ..Default::default()
        };
        for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
            let v = v.trim();
            match k.as_ref() {
                "t" => ask.t = v.to_ascii_lowercase(),
                "apikey" => ask.apikey = v.to_owned(),
                "q" => ask.q = v.chars().take(MAX_QUERY).collect(),
                "cat" => {
                    ask.cat = v
                        .split(',')
                        .filter_map(|c| c.trim().parse().ok())
                        .take(50)
                        .collect();
                }
                // « S01 » ou « 1 » ; les saisons datées (« 2024 ») restent des nombres.
                "season" => ask.season = v.trim_start_matches(['S', 's']).parse().ok(),
                "ep" => ask.ep = v.trim_start_matches(['E', 'e']).parse().ok(),
                "tmdbid" => ask.tmdbid = v.parse().ok().filter(|id| *id > 0),
                "imdbid" | "tvdbid" | "tvmazeid" | "rid" | "traktid" | "doubanid" => {
                    ask.other_id |= !v.is_empty();
                }
                "offset" => ask.offset = v.parse().unwrap_or(0),
                "limit" => ask.limit = v.parse().unwrap_or(DEFAULT_LIMIT),
                _ => {}
            }
        }
        ask.limit = ask.limit.clamp(1, MAX_LIMIT);
        ask.offset = ask.offset.min(PAGE_MAX * MAX_PAGES);
        ask
    }
}

/// Fonctions de recherche Torznab prises en charge.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    Search,
    Tv,
    Movie,
    Music,
    Book,
}

impl Kind {
    pub fn parse(t: &str) -> Option<Self> {
        Some(match t {
            "search" => Kind::Search,
            "tvsearch" | "tv-search" => Kind::Tv,
            "movie" | "movie-search" => Kind::Movie,
            "music" | "audio" | "music-search" => Kind::Music,
            "book" | "book-search" => Kind::Book,
            _ => return None,
        })
    }

    /// Catégories par défaut de chaque fonction.
    fn categories(self) -> Vec<Category> {
        match self {
            Kind::Search => Vec::new(),
            Kind::Tv => vec![Category::Serie],
            Kind::Movie => vec![Category::Film],
            Kind::Music => vec![Category::Musique],
            Kind::Book => vec![Category::Livre],
        }
    }
}

/// Catégorie Torznab d'une fiche (voir `xml::CATEGORIES`).
pub fn torznab_category(category: &str) -> u32 {
    match Category::parse(category) {
        Some(Category::Film) => 2000,
        Some(Category::Serie) => 5000,
        Some(Category::Musique) => 3000,
        Some(Category::Livre) => 7000,
        Some(Category::Logiciel) => 4000,
        Some(Category::Jeu) => 4050,
        Some(Category::Document | Category::Image | Category::Autre) | None => 8000,
    }
}

/// Catégories du catalogue qui répondent à une catégorie Torznab. Le contenu
/// X (6000) n'a pas de catégorie à lui : rien.
fn categories_of(cat: u32) -> &'static [Category] {
    match cat {
        1000..=1999 | 4050 => &[Category::Jeu],
        2000..=2999 => &[Category::Film],
        3000..=3999 => &[Category::Musique],
        4000..=4999 => &[Category::Logiciel],
        5000..=5999 => &[Category::Serie],
        7000 => &[Category::Livre, Category::Document],
        7010 => &[Category::Document],
        7001..=7999 => &[Category::Livre],
        8000..=8999 => &[Category::Document, Category::Image, Category::Autre],
        _ => &[],
    }
}

/// Résultats d'une question.
pub struct Found {
    pub rows: Vec<TorznabRow>,
    /// Fiches retenues en tout (au plus ce que `MAX_PAGES` permet de lire).
    pub total: u32,
}

pub fn run(ctx: &Context, ask: &Ask) -> Result<Found, String> {
    let kind = Kind::parse(&ask.t).ok_or("Fonction non prise en charge.")?;
    let wanted: Vec<Category> = if ask.cat.is_empty() {
        kind.categories()
    } else {
        let mut set: Vec<Category> = Vec::new();
        for c in ask.cat.iter().flat_map(|c| categories_of(*c)) {
            if !set.contains(c) {
                set.push(*c);
            }
        }
        if set.is_empty() {
            return Ok(Found {
                rows: Vec::new(),
                total: 0,
            });
        }
        set
    };
    let work = ask.tmdbid.and_then(|id| match kind {
        Kind::Tv => Some(format!("tv:{id}")),
        Kind::Movie => Some(format!("movie:{id}")),
        _ => None,
    });
    let (text, year) = split_year(&ask.q, kind);
    // Seulement un identifiant que les fiches ne connaissent pas.
    if ask.other_id && text.is_empty() && work.is_none() {
        return Ok(Found {
            rows: Vec::new(),
            total: 0,
        });
    }
    let plan = Plan {
        text: &text,
        year,
        work: work.as_deref(),
        wanted: &wanted,
        season: ask.season,
        ep: ask.ep,
        need: (ask.offset + ask.limit) as usize,
    };
    let (mut ids, mut exact) = gather(ctx, &plan)?;
    // Peu de résultats ici : on demande aux autres Veldra, puis on relit.
    if ids.len() < FEW && ask.offset == 0 && text.chars().count() >= 2 {
        let category = (wanted.len() == 1).then(|| wanted[0]);
        let outcome =
            crate::recherche::ask(&ctx.peers, &ctx.catalogue, &ctx.settings, &text, category);
        if outcome.added > 0 {
            (ids, exact) = gather(ctx, &plan)?;
        }
    }
    let total = exact.unwrap_or(ids.len() as u32);
    let page: Vec<String> = ids
        .into_iter()
        .skip(ask.offset as usize)
        .take(ask.limit as usize)
        .collect();
    let rows = ctx
        .readers
        .get()
        .torznab_rows(&page)
        .map_err(|e| e.to_string())?;
    Ok(Found { rows, total })
}

/// `collect`, élargi quand il trouve peu : Radarr envoie l'identifiant TMDB
/// avec le titre, mais beaucoup de fiches n'en ont pas (ou un faux) ; et le
/// titre peut s'écrire « Frozen II » comme « Frozen 2 ». Les fiches de
/// l'œuvre passent d'abord, puis celles du titre, puis celles de la variante.
fn gather(ctx: &Context, plan: &Plan) -> Result<(Vec<String>, Option<u32>), String> {
    let (mut ids, mut exact) = collect(ctx, plan)?;
    if ids.len() >= FEW || plan.text.is_empty() {
        return Ok((ids, exact));
    }
    let variant = numeral_variant(plan.text);
    let mut wider: Vec<Plan> = Vec::new();
    if plan.work.is_some() {
        wider.push(Plan {
            work: None,
            ..*plan
        });
    }
    if let Some(v) = variant.as_deref() {
        wider.push(Plan {
            text: v,
            work: None,
            ..*plan
        });
    }
    for p in &wider {
        if ids.len() >= plan.need {
            break;
        }
        let (more, _) = collect(ctx, p)?;
        let mut seen: HashSet<String> = ids.iter().cloned().collect();
        ids.extend(more.into_iter().filter(|id| seen.insert(id.clone())));
        exact = None;
    }
    Ok((ids, exact))
}

/// Chiffres romains et arabes échangés (« Frozen II » ↔ « Frozen 2 ») ;
/// rien s'il n'y a aucun nombre de 2 à 10 dans la question.
fn numeral_variant(text: &str) -> Option<String> {
    const ROMAN: [&str; 9] = ["II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
    let mut changed = false;
    let words: Vec<String> = text
        .split_whitespace()
        .map(|w| {
            let up = w.to_ascii_uppercase();
            if let Some(i) = ROMAN.iter().position(|r| *r == up) {
                changed = true;
                (i + 2).to_string()
            } else if let Some(r) = w.parse::<usize>().ok().filter(|n| (2..=10).contains(n)) {
                changed = true;
                ROMAN[r - 2].to_owned()
            } else {
                w.to_owned()
            }
        })
        .collect();
    changed.then(|| words.join(" "))
}

#[derive(Clone, Copy)]
struct Plan<'a> {
    text: &'a str,
    year: Option<u16>,
    work: Option<&'a str>,
    wanted: &'a [Category],
    season: Option<u16>,
    ep: Option<u16>,
    need: usize,
}

/// Fiches qui répondent à la question, des plus récentes aux plus anciennes,
/// et leur nombre exact quand aucun filtre ne s'applique après la recherche.
fn collect(ctx: &Context, plan: &Plan) -> Result<(Vec<String>, Option<u32>), String> {
    let filtered = plan.wanted.len() > 1 || plan.season.is_some() || plan.ep.is_some();
    let mut exact = None;
    let hide_adult = ctx.settings.read().map(|s| s.hide_adult).unwrap_or(true);
    let hide_publishers = ctx
        .settings
        .read()
        .ok()
        .and_then(|s| crate::catalogue::reputation::hide_threshold(&s.hide_publishers));
    let single = (plan.wanted.len() == 1).then(|| plan.wanted[0].as_str().to_owned());
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for page in 0..MAX_PAGES {
        let q = SearchQuery {
            category: single.clone(),
            query: plan.text.to_owned(),
            year_min: plan.year,
            year_max: plan.year,
            sort: "recent".into(),
            offset: page * PAGE_MAX,
            limit: PAGE_MAX,
            hide_adult,
            hide_publishers,
            work: plan.work.map(str::to_owned),
            ..Default::default()
        };
        let found = ctx.readers.heavy().search(&q).map_err(|e| e.to_string())?;
        let count = found.items.len();
        if page == 0 && !filtered {
            exact = Some(found.total);
        }
        for item in found.items {
            let category_ok = plan.wanted.is_empty()
                || Category::parse(&item.category).is_some_and(|c| plan.wanted.contains(&c));
            if category_ok
                && episode_matches(item.episode.as_ref(), plan.season, plan.ep)
                && seen.insert(item.id.clone())
            {
                ids.push(item.id);
            }
        }
        if ids.len() >= plan.need || count < PAGE_MAX as usize {
            break;
        }
    }
    Ok((ids, exact))
}

/// Saison et épisode demandés par Sonarr. Une saison seule accepte aussi
/// les épisodes de cette saison ; un épisode n'accepte que lui-même.
fn episode_matches(
    found: Option<&crate::catalogue::Episode>,
    season: Option<u16>,
    ep: Option<u16>,
) -> bool {
    if season.is_none() && ep.is_none() {
        return true;
    }
    let Some(found) = found else {
        return false;
    };
    season.is_none_or(|s| found.season == Some(s)) && ep.is_none_or(|e| found.episode == Some(e))
}

/// Radarr écrit souvent l'année dans la question (« Dune 2021 ») : pour un
/// film, elle devient un filtre au lieu d'un mot à trouver dans le titre.
fn split_year(q: &str, kind: Kind) -> (String, Option<u16>) {
    let q = q.trim();
    if kind == Kind::Movie {
        if let Some((rest, last)) = q.rsplit_once(' ') {
            let last = last.trim_matches(['(', ')']);
            if let Ok(year) = last.parse::<u16>() {
                if (1880..=2100).contains(&year) && !rest.trim().is_empty() {
                    return (rest.trim().to_owned(), Some(year));
                }
            }
        }
    }
    (q.to_owned(), None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::{add_for_tests, Catalogue, Episode, Readers};
    use std::sync::{Arc, Mutex, RwLock};

    #[test]
    fn cherche_dans_le_catalogue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        let c = Catalogue::open(&path).unwrap();
        crate::testdata::seed(&c).unwrap();
        let now = crate::import::text::now();
        let serie = Some(Category::Serie);
        add_for_tests(
            &c,
            serie,
            "Zorglub",
            Some("Zorglub.S01E02.1080p.WEB"),
            'a',
            now - 30,
        );
        add_for_tests(
            &c,
            serie,
            "Zorglub",
            Some("Zorglub.S01.MULTI.1080p"),
            'b',
            now - 20,
        );
        add_for_tests(
            &c,
            serie,
            "Zorglub",
            Some("Zorglub.S02E01.720p"),
            'c',
            now - 10,
        );
        add_for_tests(&c, Some(Category::Film), "Zorglub", None, 'd', now - 5);
        let mut settings = veldra_core::settings::Settings::default();
        settings.sources.peers = false;
        let ctx = Context {
            readers: Readers::open(&path).unwrap(),
            catalogue: Arc::new(Mutex::new(c)),
            settings: Arc::new(RwLock::new(settings)),
            peers: Default::default(),
        };
        let names = |query: &str| -> Vec<String> {
            run(&ctx, &Ask::parse(query))
                .unwrap()
                .rows
                .into_iter()
                .map(|r| r.torrent.unwrap_or(r.title))
                .collect()
        };
        assert_eq!(names("t=search&q=zorglub").len(), 4);
        assert_eq!(names("t=tvsearch&q=zorglub").len(), 3);
        assert_eq!(
            names("t=tvsearch&q=zorglub&season=1"),
            vec!["Zorglub.S01.MULTI.1080p", "Zorglub.S01E02.1080p.WEB"]
        );
        assert_eq!(
            names("t=tvsearch&q=zorglub&season=1&ep=2"),
            vec!["Zorglub.S01E02.1080p.WEB"]
        );
        assert_eq!(names("t=search&q=zorglub&cat=2000"), vec!["Zorglub"]);
        assert!(names("t=search&q=zorglub&cat=6000").is_empty());
        assert!(names("t=tvsearch&tvdbid=123").is_empty());
        assert_eq!(names("t=search&q=zorglub&limit=1&offset=1").len(), 1);
        let found = run(&ctx, &Ask::parse("t=search&q=zorglub&limit=1")).unwrap();
        assert_eq!(found.total, 4);
        // Fiche sans identifiant TMDB : Radarr l'envoie avec le titre.
        assert_eq!(names("t=movie&q=zorglub&tmdbid=438631"), vec!["Zorglub"]);
        // « Frozen II » trouve « Frozen 2 », et l'inverse.
        add_for_tests(
            &ctx.catalogue.lock().unwrap(),
            Some(Category::Film),
            "Frozen 2",
            None,
            'e',
            now - 4,
        );
        add_for_tests(
            &ctx.catalogue.lock().unwrap(),
            Some(Category::Film),
            "Rocky IV",
            None,
            'f',
            now - 3,
        );
        assert_eq!(names("t=movie&q=Frozen II"), vec!["Frozen 2"]);
        assert_eq!(names("t=search&q=rocky 4"), vec!["Rocky IV"]);
    }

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
    fn lit_les_parametres() {
        let ask = Ask::parse(
            "t=tvsearch&apikey=abc&q=The%20Office&season=S02&ep=3&cat=5000,5040&limit=500&tvdbid=73244",
        );
        assert_eq!(ask.t, "tvsearch");
        assert_eq!(ask.apikey, "abc");
        assert_eq!(ask.q, "The Office");
        assert_eq!(ask.season, Some(2));
        assert_eq!(ask.ep, Some(3));
        assert_eq!(ask.cat, vec![5000, 5040]);
        assert_eq!(ask.limit, MAX_LIMIT);
        assert!(ask.other_id);
        let ask = Ask::parse("t=movie&q=Dune+2021&tmdbid=438631");
        assert_eq!(ask.q, "Dune 2021");
        assert_eq!(ask.tmdbid, Some(438_631));
        assert_eq!(ask.limit, DEFAULT_LIMIT);
    }

    #[test]
    fn annee_d_un_film() {
        assert_eq!(
            split_year("Dune 2021", Kind::Movie),
            ("Dune".into(), Some(2021))
        );
        assert_eq!(
            split_year("Blade Runner (1982)", Kind::Movie),
            ("Blade Runner".into(), Some(1982))
        );
        assert_eq!(split_year("2012", Kind::Movie), ("2012".into(), None));
        assert_eq!(
            split_year("Dune 2021", Kind::Search),
            ("Dune 2021".into(), None)
        );
    }

    #[test]
    fn categories_torznab() {
        assert_eq!(categories_of(2040), &[Category::Film]);
        assert_eq!(categories_of(5070), &[Category::Serie]);
        assert_eq!(categories_of(4050), &[Category::Jeu]);
        assert_eq!(categories_of(4010), &[Category::Logiciel]);
        assert!(categories_of(6000).is_empty());
        assert_eq!(torznab_category("serie"), 5000);
        assert_eq!(torznab_category("jeu"), 4050);
        assert_eq!(torznab_category("inconnu"), 8000);
    }

    #[test]
    fn saison_et_episode() {
        let e = |season, episode| Episode {
            season,
            episode,
            complete: episode.is_none(),
        };
        assert!(episode_matches(None, None, None));
        assert!(!episode_matches(None, Some(1), None));
        assert!(episode_matches(Some(&e(Some(1), None)), Some(1), None));
        assert!(episode_matches(Some(&e(Some(1), Some(4))), Some(1), None));
        assert!(!episode_matches(Some(&e(Some(1), None)), Some(1), Some(4)));
        assert!(episode_matches(
            Some(&e(Some(1), Some(4))),
            Some(1),
            Some(4)
        ));
        assert!(!episode_matches(
            Some(&e(Some(2), Some(4))),
            Some(1),
            Some(4)
        ));
    }
}
