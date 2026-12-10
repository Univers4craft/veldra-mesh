//! Torznab queries (`t=search`, `tvsearch`, `movie`…) translated into
//! catalogue searches.

use std::collections::HashSet;

use veldra_core::listing::Category;

use super::{titles, Context};
use crate::catalogue::{SearchQuery, TorznabRow, PAGE_MAX};

/// Default number of results and maximum in a response.
pub const DEFAULT_LIMIT: u32 = 50;
pub const MAX_LIMIT: u32 = 100;
/// Catalogue pages read at most for a query (season,
/// episode or category filters applied after the search).
const MAX_PAGES: u32 = 6;
/// Fewer results than this: the query goes to the other Veldra instances.
const FEW: usize = 5;
/// Maximum length of a query.
const MAX_QUERY: usize = 200;

/// Parameters of a Torznab request.
#[derive(Debug, Default, PartialEq)]
pub struct Ask {
    pub t: String,
    pub apikey: String,
    pub q: String,
    /// Torznab categories requested (empty: all).
    pub cat: Vec<u32>,
    pub season: Option<u16>,
    pub ep: Option<u16>,
    pub tmdbid: Option<u64>,
    /// Identifiers that listings do not carry (IMDb, TVDB…): without
    /// another criterion, the search finds nothing rather than anything.
    pub other_id: bool,
    /// IMDb identifier ("tt0133093"): TMDB translates it into titles.
    pub imdbid: Option<String>,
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
                // "S01" or "1"; dated seasons ("2024") remain numbers.
                "season" => ask.season = v.trim_start_matches(['S', 's']).parse().ok(),
                "ep" => ask.ep = v.trim_start_matches(['E', 'e']).parse().ok(),
                "tmdbid" => ask.tmdbid = v.parse().ok().filter(|id| *id > 0),
                "imdbid" => {
                    ask.other_id |= !v.is_empty();
                    let id = v.trim_start_matches("tt");
                    if !id.is_empty() && id.len() <= 12 && id.bytes().all(|b| b.is_ascii_digit()) {
                        ask.imdbid = Some(format!("tt{id}"));
                    }
                }
                "tvdbid" | "tvmazeid" | "rid" | "traktid" | "doubanid" => {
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

/// Search functions supported.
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

    /// Default categories of each function.
    fn categories(self) -> Vec<Category> {
        match self {
            Kind::Search => Vec::new(),
            Kind::Tv => vec![Category::Series],
            Kind::Movie => vec![Category::Film],
            Kind::Music => vec![Category::Music],
            Kind::Book => vec![Category::Book],
        }
    }
}

/// Torznab category of a listing (see `xml::CATEGORIES`).
pub fn torznab_category(category: &str) -> u32 {
    match Category::parse(category) {
        Some(Category::Film) => 2000,
        Some(Category::Series) => 5000,
        Some(Category::Music) => 3000,
        Some(Category::Book) => 7000,
        Some(Category::Software) => 4000,
        Some(Category::Game) => 4050,
        Some(Category::Document | Category::Image | Category::Other) | None => 8000,
    }
}

/// Catalogue categories that answer a Torznab category. X content
/// (6000) has no category of its own: none.
fn categories_of(cat: u32) -> &'static [Category] {
    match cat {
        1000..=1999 | 4050 => &[Category::Game],
        2000..=2999 => &[Category::Film],
        3000..=3999 => &[Category::Music],
        4000..=4999 => &[Category::Software],
        5000..=5999 => &[Category::Series],
        7000 => &[Category::Book, Category::Document],
        7010 => &[Category::Document],
        7001..=7999 => &[Category::Book],
        8000..=8999 => &[Category::Document, Category::Image, Category::Other],
        _ => &[],
    }
}

/// Results of a query.
pub struct Found {
    pub rows: Vec<TorznabRow>,
    /// Listings kept in total (at most what `MAX_PAGES` allows reading).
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
    // Only an identifier that listings do not know.
    if ask.other_id && text.is_empty() && work.is_none() && ask.imdbid.is_none() {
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
        tmdb: ask.tmdbid,
        imdb: ask.imdbid.as_deref(),
        media: match kind {
            Kind::Movie => Some(titles::Media::Movie),
            Kind::Tv => Some(titles::Media::Tv),
            Kind::Search => Some(titles::Media::Any),
            _ => None,
        },
    };
    let (mut ids, mut exact) = gather(ctx, &plan)?;
    // Few results here: we ask the other Veldra instances, then re-read.
    if ids.len() < FEW && ask.offset == 0 && text.chars().count() >= 2 {
        let category = (wanted.len() == 1).then(|| wanted[0]);
        let outcome =
            crate::peer_search::ask(&ctx.peers, &ctx.catalogue, &ctx.settings, &text, category);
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

/// `collect`, widened when it finds little: Radarr sends the TMDB identifier
/// with the title, but many listings do not have one (or a wrong one); a
/// title is written in several ways ("Frozen II", "Frozen 2", "La
/// Reine des Neiges 2"). Order: listings of the work, of the requested title, of
/// its variants, then of the work's TMDB titles and their variants.
fn gather(ctx: &Context, plan: &Plan) -> Result<(Vec<String>, Option<u32>), String> {
    // Nothing to look for (no title, work or IMDb id): the latest listings,
    // like the RSS feed of any Torznab indexer. Prowlarr's connection test
    // sends exactly this and refuses an indexer that returns nothing.
    if plan.text.is_empty() && plan.work.is_none() && plan.imdb.is_none() {
        let latest = collect(ctx, plan)?;
        return Ok((latest.ids, latest.exact));
    }
    // Without title or work (IMDb alone), the whole catalogue would answer.
    let first = if plan.text.is_empty() && plan.work.is_none() {
        Collected::default()
    } else {
        collect(ctx, plan)?
    };
    // Enough listings, and one does carry the requested title (or the requested
    // work): nothing to widen. Many listings without the right title
    // ("La Reine des Neiges 2" finds "The Snow Queen") is not enough.
    let wanted = |c: &Collected| plan.work.is_some() || c.has_title(plan.text);
    if first.ids.len() >= FEW && wanted(&first) {
        let exact = first.exact;
        return Ok((first.promote(&[plan.text.to_owned()]), exact));
    }
    let mut extra = Collected::default();
    let mut tried: Vec<String> = Vec::new();
    let mut add = |extra: &mut Collected, texts: Vec<String>| -> Result<(), String> {
        for t in texts {
            if extra.ids.len() >= plan.need
                || tried.iter().any(|d| d.eq_ignore_ascii_case(&t))
                || (t.eq_ignore_ascii_case(plan.text) && plan.work.is_none())
            {
                continue;
            }
            let more = collect(
                ctx,
                &Plan {
                    text: &t,
                    work: None,
                    ..*plan
                },
            )?;
            tried.push(t);
            extra.merge(more);
        }
        Ok(())
    };
    // 1. The title without the work, and in Roman ↔ Arabic numerals.
    let mut texts: Vec<String> = Vec::new();
    if !plan.text.is_empty() {
        if plan.work.is_some() {
            texts.push(plan.text.to_owned());
        }
        texts.extend(titles::numeral_variant(plan.text));
    }
    add(&mut extra, texts)?;
    // 2. The work's titles on TMDB (French, English, original…), as long
    //    as no listing carries the requested title.
    let mut good: Vec<String> = vec![plan.text.to_owned()];
    let found_title = |c: &Collected| c.has_title(plan.text) || plan.text.is_empty();
    let enough = first.ids.len() + extra.ids.len() >= FEW;
    if !(enough && (found_title(&first) || found_title(&extra))) {
        if let Some(media) = plan.media {
            let look = titles::Lookup {
                media,
                tmdb: plan.tmdb,
                imdb: plan.imdb,
                text: plan.text,
                year: plan.year,
            };
            let names = titles::tmdb_titles(&look);
            let mut more: Vec<String> = Vec::new();
            for t in &names {
                more.push(t.clone());
                more.extend(titles::numeral_variant(t));
            }
            add(&mut extra, more)?;
            good.extend(names);
        }
    }
    // 3. Last, loose spellings (without articles or punctuation),
    //    which also bring back neighboring listings.
    let found_good = |c: &Collected| good.iter().any(|g| c.has_title(g));
    if !(first.ids.len() + extra.ids.len() >= FEW && (found_good(&first) || found_good(&extra))) {
        let loose: Vec<String> = good.iter().flat_map(|g| titles::variants(g)).collect();
        add(&mut extra, loose)?;
    }
    if extra.ids.is_empty() {
        let exact = first.exact;
        return Ok((first.promote(&good), exact));
    }
    // The right title first: what the query found as is comes
    // after the other spellings if it did not find it.
    let (head, tail) = if wanted(&first) {
        (first, extra)
    } else {
        (extra, first)
    };
    let mut all = head;
    all.merge(tail);
    Ok((all.promote(&good), None))
}

/// Listings found by `collect` and their titles.
#[derive(Default)]
struct Collected {
    ids: Vec<String>,
    titles: Vec<String>,
    /// Exact number, when no filter applies after the search.
    exact: Option<u32>,
}

impl Collected {
    /// True if a listing carries this title (accents, punctuation, small words
    /// and Roman numerals set aside).
    fn has_title(&self, title: &str) -> bool {
        self.titles.iter().any(|t| titles::same_title(t, title))
    }

    /// The listings that carry one of the right titles first, in their order.
    fn promote(self, good: &[String]) -> Vec<String> {
        let (mut good, rest): (Vec<_>, Vec<_>) = self
            .ids
            .into_iter()
            .zip(self.titles)
            .partition(|(_, t)| good.iter().any(|g| titles::same_title(t, g)));
        good.extend(rest);
        good.into_iter().map(|(id, _)| id).collect()
    }

    fn merge(&mut self, other: Collected) {
        let mut seen: HashSet<String> = self.ids.iter().cloned().collect();
        for (id, title) in other.ids.into_iter().zip(other.titles) {
            if seen.insert(id.clone()) {
                self.ids.push(id);
                self.titles.push(title);
            }
        }
    }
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
    tmdb: Option<u64>,
    imdb: Option<&'a str>,
    /// Movies and series only: TMDB titles make no sense elsewhere.
    media: Option<titles::Media>,
}

/// Listings that answer the query, from most recent to oldest,
/// and their exact number when no filter applies after the search.
fn collect(ctx: &Context, plan: &Plan) -> Result<Collected, String> {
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
    let mut names = Vec::new();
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
                names.push(item.title);
            }
        }
        if ids.len() >= plan.need || count < PAGE_MAX as usize {
            break;
        }
    }
    Ok(Collected {
        ids,
        titles: names,
        exact,
    })
}

/// Season and episode requested by Sonarr. A season alone also accepts
/// the episodes of that season; an episode accepts only itself.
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

/// Radarr often writes the year in the query ("Dune 2021"): for a
/// movie, it becomes a filter instead of a word to find in the title.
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
    fn searches_the_catalog() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        let c = Catalogue::open(&path).unwrap();
        crate::testdata::seed(&c).unwrap();
        let now = crate::import::text::now();
        let series = Some(Category::Series);
        add_for_tests(
            &c,
            series,
            "Zorglub",
            Some("Zorglub.S01E02.1080p.WEB"),
            'a',
            now - 30,
        );
        add_for_tests(
            &c,
            series,
            "Zorglub",
            Some("Zorglub.S01.MULTI.1080p"),
            'b',
            now - 20,
        );
        add_for_tests(
            &c,
            series,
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
        // Nothing asked (Prowlarr's connection test, RSS feeds): the latest
        // listings, newest first, in the requested categories.
        let latest = names("t=search");
        assert!(latest.len() >= 4);
        assert_eq!(latest[0], "Zorglub");
        assert_eq!(names("t=search&limit=2").len(), 2);
        assert_eq!(names("t=search&cat=5000")[0], "Zorglub.S02E01.720p");
        assert!(names("t=search&cat=6000").is_empty());
        // Listing without a TMDB identifier: Radarr sends it with the title.
        assert_eq!(names("t=movie&q=zorglub&tmdbid=438631"), vec!["Zorglub"]);
        // "Frozen II" finds "Frozen 2", and the reverse.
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
        // Many listings, but none with the requested title: the other
        // spellings pass anyway, and first.
        let noise = ["Alpha", "Bravo", "Charlie", "Delta", "Echo", "Foxtrot"];
        for (i, (h, word)) in ['1', '2', '3', '4', '5', '6']
            .into_iter()
            .zip(noise)
            .enumerate()
        {
            add_for_tests(
                &ctx.catalogue.lock().unwrap(),
                Some(Category::Film),
                &format!("Rocky Ivanhoe {word}"),
                None,
                h,
                now - 100 - i as u64,
            );
        }
        let found = names("t=movie&q=Rocky IV");
        assert_eq!(found[0], "Rocky IV");
        assert_eq!(found.len(), 7);
        let found = names("t=movie&q=Rocky 4");
        assert_eq!(found[0], "Rocky IV");
        // Small words and punctuation: "The Zorglub:" finds "Zorglub".
        assert_eq!(names("t=movie&q=The Zorglub:"), vec!["Zorglub"]);
        // IMDb alone, without TMDB to translate it: nothing rather than everything.
        assert!(names("t=movie&imdbid=tt4520988").is_empty());
    }

    #[test]
    fn reads_the_parameters() {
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
        let ask = Ask::parse("t=movie&imdbid=tt4520988");
        assert_eq!(ask.imdbid.as_deref(), Some("tt4520988"));
        assert!(Ask::parse("t=movie&imdbid=tt12'x").imdbid.is_none());
    }

    #[test]
    fn year_of_a_movie() {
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
        assert_eq!(categories_of(5070), &[Category::Series]);
        assert_eq!(categories_of(4050), &[Category::Game]);
        assert_eq!(categories_of(4010), &[Category::Software]);
        assert!(categories_of(6000).is_empty());
        assert_eq!(torznab_category("serie"), 5000);
        assert_eq!(torznab_category("jeu"), 4050);
        assert_eq!(torznab_category("inconnu"), 8000);
    }

    #[test]
    fn season_and_episode() {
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
