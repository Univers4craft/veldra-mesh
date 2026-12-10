//! Reputation of sharers (#29), computed on this PC, without a server.
//!
//! It comes from the signed ratings (see `reviews`) left on the listings of
//! each sharer, weighted according to who wrote them:
//! - their own ratings count the most;
//! - then the authors we trust: those whose listing we have
//!   rated well ourselves;
//! - keys that paid their proof-of-work stamp (see
//!   `crate::quotas`): a stamp is bought with computation, it is not worth
//!   trust;
//! - a key that has been rating for more than two weeks counts a little;
//! - a brand-new key counts little.
//!
//! Against fake accounts: each author has only one vote per sharer
//! (the average of their ratings on their listings), and each kind of author has
//! a bounded total weight per sharer: all the new keys together
//! weigh at most as much as one trusted author, the old ones as two,
//! the stamped keys as three.
//!
//! A review often targets a torrent, which several sharers can
//! republish: it only counts if a single sharer has this torrent on this
//! PC. When several have it, nothing says which one the author rated: the review
//! counts for nobody. Republishing someone else's torrent therefore
//! steals neither their ratings nor their trust. A sharer without reviews starts
//! from zero ("nouveau"); the number of their listings stays bounded by the
//! per-key quotas (#24).
//!
//! Masked sharers (#23) are not concerned: their listings and
//! their reviews have already left this PC. The masks stay private: only the
//! ratings circulate.
//!
//! The computation is redone after each peer sync and after each review
//! written here. The listings of badly rated sharers are stored in
//! `fiches_reputation`, by identifier: the catalogue list drops them
//! or puts them at the bottom without re-reading the listings (see `view_indexes`).

use std::collections::{HashMap, HashSet};

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::Catalogue;

/// Neutral rating: below it, the review pulls the reputation down.
const NEUTRAL: f64 = 3.0;
/// Fictitious weight of neutral reviews added to each sharer: a few reviews are
/// not enough to make a reputation.
const PRIOR: f64 = 2.0;
/// Weight of each kind of author.
const W_ME: f64 = 3.0;
const W_TRUSTED: f64 = 1.0;
const W_STAMPED: f64 = 1.0;
const W_AGED: f64 = 0.5;
const W_NEW: f64 = 0.25;
/// Total weight at most, per sharer, of new keys and old keys
/// without a stamp.
const CAP_NEW: f64 = 1.0;
const CAP_AGED: f64 = 2.0;
const CAP_STAMPED: f64 = 3.0;
const CAP_TRUSTED: f64 = 6.0;
/// A key is "old" after two weeks and three reviews received.
const AGED_AFTER: i64 = 14 * 24 * 3600;
const AGED_REVIEWS: i64 = 3;
/// Rating from me that makes a sharer someone trusted.
const TRUST_RATING: f64 = 4.0;

/// Score thresholds (from −2 to +2).
pub use veldra_core::catalogue_sql::{BAD, DOUBTFUL};
const RELIABLE: f64 = 0.5;
/// Below this review weight, the sharer stays "new".
const KNOWN_WEIGHT: f64 = 0.5;

/// Reputation of a sharer, for the listing.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reputation {
    /// "fiable", "neutre", "nouveau", "douteux" or "pieges".
    pub rank: &'static str,
    /// Score from −2 (very badly rated) to +2.
    pub score: f64,
    /// Different authors who rated their listings.
    pub reviewers: u32,
}

pub use veldra_core::catalogue_sql::hide_threshold;

pub fn rank(score: f64, weight: f64) -> &'static str {
    if score <= BAD {
        "pieges"
    } else if score <= DOUBTFUL {
        "douteux"
    } else if weight < KNOWN_WEIGHT {
        "nouveau"
    } else if score >= RELIABLE {
        "fiable"
    } else {
        "neutre"
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Kind {
    Me,
    Trusted,
    Stamped,
    Aged,
    New,
}

#[derive(Default)]
struct Tally {
    /// Per kind of author: (sum of weights, sum of weights × deviation).
    sums: HashMap<Kind, (f64, f64)>,
    reviewers: u32,
}

impl Tally {
    fn add(&mut self, kind: Kind, average: f64) {
        let w = match kind {
            Kind::Me => W_ME,
            Kind::Trusted => W_TRUSTED,
            Kind::Stamped => W_STAMPED,
            Kind::Aged => W_AGED,
            Kind::New => W_NEW,
        };
        let e = self.sums.entry(kind).or_default();
        e.0 += w;
        e.1 += w * (average - NEUTRAL);
        self.reviewers += 1;
    }

    /// (score, total weight).
    fn score(&self) -> (f64, f64) {
        let (mut weight, mut sum) = (0.0, 0.0);
        for (kind, (w, s)) in &self.sums {
            let cap = match kind {
                Kind::New => CAP_NEW,
                Kind::Aged => CAP_AGED,
                Kind::Stamped => CAP_STAMPED,
                Kind::Trusted => CAP_TRUSTED,
                Kind::Me => f64::INFINITY,
            };
            let scale = if *w > cap { cap / w } else { 1.0 };
            weight += w * scale;
            sum += s * scale;
        }
        (sum / (weight + PRIOR), weight)
    }
}

impl Catalogue {
    pub(super) fn init_reputation(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS publisher_reputation (
                 publisher TEXT PRIMARY KEY,
                 score REAL NOT NULL,
                 weight REAL NOT NULL,
                 reviewers INTEGER NOT NULL
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS fiches_reputation (
                 id TEXT PRIMARY KEY,
                 score REAL NOT NULL
             ) WITHOUT ROWID;
             CREATE TRIGGER IF NOT EXISTS fiches_reputation_delete AFTER DELETE ON fiches
             BEGIN DELETE FROM fiches_reputation WHERE id = old.id; END;
             -- A new listing from a badly rated sharer takes its rank
             -- right away, without waiting for the next computation.
             CREATE TRIGGER IF NOT EXISTS fiches_reputation_insert AFTER INSERT ON fiches
             BEGIN
                 INSERT OR REPLACE INTO fiches_reputation (id, score)
                 SELECT new.id, score FROM publisher_reputation
                 WHERE publisher = new.publisher AND score <= -0.4;
             END;",
        )
    }

    /// Recomputes the reputation of all rated sharers. Only reads the
    /// reviews and, for each, the key of the targeted listing: fast even on a
    /// large catalogue.
    pub fn refresh_reputation(&self, now: u64) -> rusqlite::Result<usize> {
        // My keys: the authors of the reviews written on this PC.
        let me: HashSet<String> = {
            let mut stmt = self
                .db
                .prepare("SELECT DISTINCT author FROM reviews WHERE mine = 1")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // (sharer, author, rating) of each review on a known listing.
        let votes: Vec<(String, String, f64)> = {
            let mut stmt = self.db.prepare(
                "SELECT f.publisher, v.author, v.rating FROM reviews v
                     JOIN fiches f ON f.id = v.target WHERE v.rating > 0
                 UNION ALL
                 SELECT MIN(f.publisher), v.author, MIN(v.rating) FROM reviews v
                     JOIN fiche_hashes h ON h.hash = v.target
                     JOIN fiches f ON f.id = h.id
                 WHERE v.rating > 0
                 GROUP BY v.target, v.author
                 HAVING COUNT(DISTINCT f.publisher) = 1",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as f64))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // One vote per author and per sharer: the average of their ratings.
        let mut voices: HashMap<(String, String), (f64, u32)> = HashMap::new();
        for (publisher, author, rating) in votes {
            if publisher.eq_ignore_ascii_case(&author) {
                continue;
            }
            let e = voices.entry((publisher, author)).or_default();
            e.0 += rating;
            e.1 += 1;
        }
        // Trust: sharers I rated well.
        let trusted: HashSet<&str> = voices
            .iter()
            .filter(|((_, a), (sum, n))| me.contains(a) && sum / f64::from(*n) >= TRUST_RATING)
            .map(|((p, _), _)| p.as_str())
            .collect();
        let mut kinds: HashMap<String, Kind> = HashMap::new();
        let mut tallies: HashMap<String, Tally> = HashMap::new();
        for ((publisher, author), (sum, n)) in &voices {
            let kind = match kinds.get(author) {
                Some(k) => *k,
                None => {
                    let k = self.kind_of(author, &me, &trusted, now)?;
                    kinds.insert(author.clone(), k);
                    k
                }
            };
            tallies
                .entry(publisher.clone())
                .or_default()
                .add(kind, sum / f64::from(*n));
        }

        let tx = self.db.unchecked_transaction()?;
        tx.execute("DELETE FROM publisher_reputation", [])?;
        tx.execute("DELETE FROM fiches_reputation", [])?;
        for (publisher, tally) in &tallies {
            let (score, weight) = tally.score();
            tx.execute(
                "INSERT INTO publisher_reputation (publisher, score, weight, reviewers)
                 VALUES (?1, ?2, ?3, ?4)",
                params![publisher, score, weight, tally.reviewers],
            )?;
            if score <= DOUBTFUL {
                // Through the keys index: only reads the listings of this sharer.
                tx.execute(
                    "INSERT OR REPLACE INTO fiches_reputation (id, score)
                     SELECT id, ?2 FROM fiches WHERE publisher = ?1",
                    params![publisher, score],
                )?;
            }
        }
        tx.commit()?;
        Ok(tallies.len())
    }

    fn kind_of(
        &self,
        author: &str,
        me: &HashSet<String>,
        trusted: &HashSet<&str>,
        now: u64,
    ) -> rusqlite::Result<Kind> {
        if me.contains(author) {
            return Ok(Kind::Me);
        }
        if trusted.contains(author) {
            return Ok(Kind::Trusted);
        }
        let bits = self.key_work(author)?.map_or(0, |(_, b)| b);
        if crate::quotas::stamped(bits) {
            return Ok(Kind::Stamped);
        }
        let (first, count): (Option<i64>, i64) = self.db.query_row(
            "SELECT MIN(received_at), COUNT(*) FROM reviews WHERE author = ?1",
            [author],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let aged = first.is_some_and(|f| f <= now as i64 - AGED_AFTER) && count >= AGED_REVIEWS;
        Ok(if aged { Kind::Aged } else { Kind::New })
    }

    /// Reputation of a sharer; "nouveau" if they have no reviews yet.
    pub fn reputation_of(&self, publisher: &str) -> rusqlite::Result<Reputation> {
        let row: Option<(f64, f64, u32)> = self
            .db
            .query_row(
                "SELECT score, weight, reviewers FROM publisher_reputation WHERE publisher = ?1",
                [publisher],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (score, weight, reviewers) = row.unwrap_or((0.0, 0.0, 0));
        Ok(Reputation {
            rank: rank(score, weight),
            score: (score * 100.0).round() / 100.0,
            reviewers,
        })
    }
}

/// SQL condition: the listing `f` comes from a sharer whose score is at
/// most `?`. Only reads identifiers (covering index).
pub(super) use veldra_core::catalogue_sql::BELOW_SQL;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, Listing, ListingBody, FORMAT_VERSION};
    use veldra_core::review::{Review, ReviewBody, REVIEW_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::SearchQuery;

    const NOW: u64 = 10_000_000;

    fn listing(id: &Identity, title: &str) -> Listing {
        ListingBody {
            version: FORMAT_VERSION,
            category: Category::Film,
            title: title.into(),
            year: Some(2020),
            description: String::new(),
            tags: Vec::new(),
            details: BTreeMap::new(),
            external_ids: BTreeMap::from([("essai".to_owned(), title.to_owned())]),
            size_bytes: 1,
            magnet: None,
            image_hex: None,
            licence: String::new(),
            publisher: id.public_key_hex(),
            publisher_name: "Partageur".into(),
            published_at: 1,
        }
        .sign(id)
        .unwrap()
    }

    fn review(target: &str, key: &Identity, rating: u8) -> Review {
        ReviewBody {
            version: REVIEW_VERSION,
            target: target.into(),
            rating,
            text: "avis".into(),
            author: key.public_key_hex(),
            author_name: "x".into(),
            written_at: 1,
        }
        .sign(key)
        .unwrap()
    }

    fn rank_of(c: &Catalogue, p: &Identity) -> &'static str {
        c.refresh_reputation(NOW).unwrap();
        c.reputation_of(&p.public_key_hex()).unwrap().rank
    }

    fn listed(c: &Catalogue, hide: Option<f64>) -> Vec<String> {
        c.search(&SearchQuery {
            limit: 50,
            hide_publishers: hide,
            ..Default::default()
        })
        .unwrap()
        .items
        .into_iter()
        .map(|f| f.title)
        .collect()
    }

    #[test]
    fn sharer_without_reviews_is_new() {
        let c = Catalogue::in_memory().unwrap();
        let p = Identity::generate();
        c.insert(&listing(&p, "A"), "pair").unwrap();
        assert_eq!(rank_of(&c, &p), "nouveau");
    }

    #[test]
    fn my_ratings_and_trusted_ones_count() {
        let c = Catalogue::in_memory().unwrap();
        let (good, bad, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let g = listing(&good, "Bon");
        let b = listing(&bad, "Piège");
        c.insert(&g, "pair").unwrap();
        c.insert(&b, "pair").unwrap();
        c.insert_review(&review(&g.id(), &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &good), "fiable");
        // My rating alone at 1 star is enough to classify them as "piégé".
        c.insert_review(&review(&b.id(), &me, 1), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &bad), "pieges");
    }

    #[test]
    fn new_keys_do_not_suffice_to_sink_a_sharer() {
        let c = Catalogue::in_memory().unwrap();
        let victim = Identity::generate();
        let f = listing(&victim, "Honnête");
        c.insert(&f, "pair").unwrap();
        // A hundred brand-new fake keys put one star.
        for _ in 0..100 {
            let sybil = Identity::generate();
            assert_eq!(
                c.insert_review(&review(&f.id(), &sybil, 1), NOW, false),
                Ok(true)
            );
        }
        // At worst "douteux" (sorted lower), never hidden by default.
        assert_eq!(rank_of(&c, &victim), "douteux");
        let rep = c.reputation_of(&victim.public_key_hex()).unwrap();
        assert!(rep.score > BAD, "{rep:?}");
        assert_eq!(rep.reviewers, 100);
    }

    #[test]
    fn one_vote_per_author_and_per_sharer() {
        let c = Catalogue::in_memory().unwrap();
        let (p, me) = (Identity::generate(), Identity::generate());
        for i in 0..5 {
            let f = listing(&p, &format!("F{i}"));
            c.insert(&f, "pair").unwrap();
            c.insert_review(&review(&f.id(), &me, 1), NOW, true)
                .unwrap();
        }
        c.refresh_reputation(NOW).unwrap();
        assert_eq!(c.reputation_of(&p.public_key_hex()).unwrap().reviewers, 1);
    }

    #[test]
    fn trust_flows_through_my_good_ratings() {
        let c = Catalogue::in_memory().unwrap();
        let (friend, target, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let ff = listing(&friend, "Ami");
        let tf = listing(&target, "Cible");
        c.insert(&ff, "pair").unwrap();
        c.insert(&tf, "pair").unwrap();
        // The friend alone, new key: barely doubtful (one star, weight 0.25).
        c.insert_review(&review(&tf.id(), &friend, 1), NOW, false)
            .unwrap();
        assert_eq!(rank_of(&c, &target), "nouveau");
        // I rated the friend well: their voice counts fully.
        c.insert_review(&review(&ff.id(), &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &target), "douteux");
    }

    #[test]
    fn badly_rated_listings_sorted_down_or_hidden() {
        let c = Catalogue::in_memory().unwrap();
        let (good, bad, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        // The trap comes last: it would be first among the recent additions.
        let g1 = listing(&good, "Bon 1");
        c.insert(&g1, "pair").unwrap();
        c.insert(&listing(&good, "Bon 2"), "pair").unwrap();
        let b = listing(&bad, "Piège");
        c.insert(&b, "pair").unwrap();
        c.db.execute_batch(
            "UPDATE fiches SET added_at = 1 WHERE title = 'Bon 1';
             UPDATE fiches SET added_at = 2 WHERE title = 'Bon 2';
             UPDATE fiches SET added_at = 3 WHERE title = 'Piège';",
        )
        .unwrap();
        assert_eq!(listed(&c, None), ["Piège", "Bon 2", "Bon 1"]);
        c.insert_review(&review(&b.id(), &me, 2), NOW, true)
            .unwrap();
        c.refresh_reputation(NOW).unwrap();
        // Doubtful: sorted at the bottom, not hidden at the "pièges" threshold.
        assert_eq!(listed(&c, Some(BAD)), ["Bon 2", "Bon 1", "Piège"]);
        // Pagination: the second page starts where the first ends.
        let page = |offset| {
            c.search(&SearchQuery {
                limit: 1,
                offset,
                hide_publishers: Some(BAD),
                ..Default::default()
            })
            .unwrap()
            .items
            .into_iter()
            .map(|f| f.title)
            .collect::<Vec<_>>()
        };
        assert_eq!(
            [page(0), page(1), page(2)].concat(),
            ["Bon 2", "Bon 1", "Piège"]
        );
        // Hidden at the "douteux" threshold, and no longer counted.
        let found = c
            .search(&SearchQuery {
                limit: 50,
                hide_publishers: Some(DOUBTFUL),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.total, 2);
        assert_eq!(found.items.len(), 2);
        // The trap listing carries its rank in the grid.
        let all = c
            .search(&SearchQuery {
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let p = all.items.iter().find(|f| f.title == "Piège").unwrap();
        assert_eq!(p.publisher_rank, Some("douteux"));
        // A new listing from the same sharer takes its rank right away.
        c.insert(&listing(&bad, "Piège 2"), "pair").unwrap();
        assert_eq!(listed(&c, Some(DOUBTFUL)).len(), 2);
    }

    #[test]
    fn trigger_threshold_follows_doubtful() {
        // The insertion trigger writes -0.4 hard-coded: it must follow DOUBTFUL.
        assert_eq!(DOUBTFUL, -0.4);
    }

    #[test]
    fn republishing_anothers_torrent_steals_neither_ratings_nor_trust() {
        let c = Catalogue::in_memory().unwrap();
        let (honest, thief, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let magnet = format!("magnet:?xt=urn:btih:{}", "ab".repeat(20));
        let with_magnet = |id: &Identity, title: &str| {
            let mut body = listing(id, title).body;
            body.magnet = Some(magnet.clone());
            body.sign(id).unwrap()
        };
        let original = with_magnet(&honest, "Original");
        c.insert(&original, "pair").unwrap();
        let copy = with_magnet(&thief, "Copie");
        let target = c.review_target(&original.id()).unwrap().unwrap();
        assert_ne!(target, original.id(), "l'avis vise le torrent");
        c.insert_review(&review(&target, &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &honest), "fiable");
        // The thief republishes the torrent: the review no longer counts for
        // anybody, and above all not for them.
        c.insert(&copy, "pair").unwrap();
        assert_eq!(rank_of(&c, &thief), "nouveau");
        assert_eq!(rank_of(&c, &honest), "nouveau");
        // Their copy gone (masked), the original gets its rating back.
        c.mask_publisher(&thief.public_key_hex(), "", NOW).unwrap();
        assert_eq!(rank_of(&c, &honest), "fiable");
    }

    #[test]
    fn stamp_keys_are_bounded() {
        let c = Catalogue::in_memory().unwrap();
        let victim = Identity::generate();
        let f = listing(&victim, "Honnête");
        c.insert(&f, "pair").unwrap();
        for _ in 0..20 {
            let sybil = Identity::generate();
            let key = sybil.public_key_hex();
            // "Paid" stamp (written directly: the computation would be long).
            c.db.execute(
                "INSERT INTO key_work (publisher, nonce, bits) VALUES (?1, 0, 30)",
                [&key],
            )
            .unwrap();
            c.insert_review(&review(&f.id(), &sybil, 1), NOW, false)
                .unwrap();
        }
        c.refresh_reputation(NOW).unwrap();
        let rep = c.reputation_of(&victim.public_key_hex()).unwrap();
        // Weight capped at 3: -6 / (3 + 2) = -1.2. Trap, but no worse than
        // three trusted authors agreeing with each other.
        assert!((rep.score - -1.2).abs() < 0.01, "{rep:?}");
    }
}
