//! Réputation des partageurs (#29), calculée sur ce PC, sans serveur.
//!
//! Elle vient des notes signées (voir `reviews`) laissées sur les fiches de
//! chaque partageur, pesées selon qui les a écrites :
//! - ses propres notes comptent le plus ;
//! - puis les auteurs en qui on a confiance : ceux dont on a soi-même bien
//!   noté une fiche ;
//! - les clés qui ont payé leur tampon de preuve de travail (voir
//!   `crate::quotas`) : un tampon s'achète en calcul, il ne vaut pas la
//!   confiance ;
//! - une clé qui note depuis plus de deux semaines compte un peu ;
//! - une clé toute neuve compte peu.
//!
//! Contre les faux comptes : chaque auteur n'a qu'une voix par partageur
//! (la moyenne de ses notes sur ses fiches), et chaque sorte d'auteur a
//! un poids total borné par partageur : toutes les clés neuves réunies
//! pèsent au plus comme un auteur de confiance, les anciennes comme deux,
//! les clés à tampon comme trois.
//!
//! Un avis vise souvent un torrent, que plusieurs partageurs peuvent
//! republier : il ne compte que pour le premier partageur de ce torrent
//! arrivé sur ce PC (`hash_origin`, gardé même si sa fiche est refaite).
//! Republier le torrent d'un autre n'en vole donc ni les notes ni la
//! confiance. Un partageur sans avis part
//! de zéro (« nouveau ») ; le nombre de ses fiches reste borné par les
//! quotas par clé (#24).
//!
//! Les partageurs masqués (#23) ne sont pas concernés : leurs fiches et
//! leurs avis ont déjà quitté ce PC. Les masques restent privés : seules les
//! notes circulent.
//!
//! Le calcul est refait après chaque relevé des pairs et après chaque avis
//! écrit ici. Les fiches des partageurs mal notés sont rangées dans
//! `fiches_reputation`, par identifiant : la liste du catalogue les écarte
//! ou les range en bas sans relire les fiches (voir `index_vues`).

use std::collections::{HashMap, HashSet};

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::Catalogue;

/// Note neutre : en dessous, l'avis tire la réputation vers le bas.
const NEUTRAL: f64 = 3.0;
/// Poids fictif d'avis neutres ajouté à chaque partageur : quelques avis ne
/// suffisent pas à faire une réputation.
const PRIOR: f64 = 2.0;
/// Poids de chaque sorte d'auteur.
const W_ME: f64 = 3.0;
const W_TRUSTED: f64 = 1.0;
const W_STAMPED: f64 = 1.0;
const W_AGED: f64 = 0.5;
const W_NEW: f64 = 0.25;
/// Poids total au plus, par partageur, des clés neuves et des clés anciennes
/// sans tampon.
const CAP_NEW: f64 = 1.0;
const CAP_AGED: f64 = 2.0;
const CAP_STAMPED: f64 = 3.0;
const CAP_TRUSTED: f64 = 6.0;
/// Une clé est « ancienne » après deux semaines et trois avis reçus.
const AGED_AFTER: i64 = 14 * 24 * 3600;
const AGED_REVIEWS: i64 = 3;
/// Note de ma part qui fait d'un partageur quelqu'un de confiance.
const TRUST_RATING: f64 = 4.0;

/// Seuils de score (de −2 à +2).
pub const DOUBTFUL: f64 = -0.4;
pub const BAD: f64 = -1.0;
const RELIABLE: f64 = 0.5;
/// En dessous de ce poids d'avis, le partageur reste « nouveau ».
const KNOWN_WEIGHT: f64 = 0.5;

/// Réputation d'un partageur, pour la fiche.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Reputation {
    /// « fiable », « neutre », « nouveau », « douteux » ou « pieges ».
    pub rank: &'static str,
    /// Score de −2 (très mal noté) à +2.
    pub score: f64,
    /// Auteurs différents qui ont noté ses fiches.
    pub reviewers: u32,
}

/// Seuil de score sous lequel les fiches sont cachées, d'après le réglage
/// `hide_publishers` : « jamais », « pieges » ou « douteux ».
pub fn hide_threshold(setting: &str) -> Option<f64> {
    match setting {
        "douteux" => Some(DOUBTFUL),
        "pieges" => Some(BAD),
        _ => None,
    }
}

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
    /// Par sorte d'auteur : (somme des poids, somme des poids × écart).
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

    /// (score, poids total).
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
             CREATE TABLE IF NOT EXISTS hash_origin (
                 hash TEXT PRIMARY KEY,
                 publisher TEXT NOT NULL
             ) WITHOUT ROWID;
             -- Premier partageur de chaque torrent arrivé sur ce PC.
             CREATE TRIGGER IF NOT EXISTS hash_origin_insert AFTER INSERT ON fiche_hashes
             BEGIN
                 INSERT OR IGNORE INTO hash_origin (hash, publisher)
                 SELECT new.hash, publisher FROM fiches WHERE id = new.id;
             END;
             CREATE TRIGGER IF NOT EXISTS fiches_reputation_delete AFTER DELETE ON fiches
             BEGIN DELETE FROM fiches_reputation WHERE id = old.id; END;
             -- Une nouvelle fiche d'un partageur mal noté prend son rang
             -- tout de suite, sans attendre le prochain calcul.
             CREATE TRIGGER IF NOT EXISTS fiches_reputation_insert AFTER INSERT ON fiches
             BEGIN
                 INSERT OR REPLACE INTO fiches_reputation (id, score)
                 SELECT new.id, score FROM publisher_reputation
                 WHERE publisher = new.publisher AND score <= -0.4;
             END;",
        )
    }

    /// Recalcule la réputation de tous les partageurs notés. Ne lit que les
    /// avis et, pour chacun, la clé de la fiche visée : rapide même sur un
    /// gros catalogue.
    pub fn refresh_reputation(&self, now: u64) -> rusqlite::Result<usize> {
        // Mes clés : les auteurs des avis écrits sur ce PC.
        let me: HashSet<String> = {
            let mut stmt = self
                .db
                .prepare("SELECT DISTINCT author FROM reviews WHERE mine = 1")?;
            let rows = stmt.query_map([], |r| r.get(0))?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // Torrents notés d'avant `hash_origin` : le plus ancien partageur
        // connu (ordre d'arrivée), une fois pour toutes. Les torrents qui ne
        // sont plus ni au catalogue ni notés sont oubliés.
        self.db.execute_batch(
            "INSERT OR IGNORE INTO hash_origin (hash, publisher)
             SELECT t.target, (SELECT f.publisher FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                               WHERE h.hash = t.target ORDER BY f.rowid LIMIT 1)
             FROM (SELECT DISTINCT target FROM reviews) t
             WHERE EXISTS (SELECT 1 FROM fiche_hashes h WHERE h.hash = t.target);
             DELETE FROM hash_origin
             WHERE hash NOT IN (SELECT hash FROM fiche_hashes)
               AND hash NOT IN (SELECT target FROM reviews);",
        )?;
        // (partageur, auteur, note) de chaque avis sur une fiche connue.
        let votes: Vec<(String, String, f64)> = {
            let mut stmt = self.db.prepare(
                "SELECT f.publisher, v.author, v.rating FROM reviews v
                     JOIN fiches f ON f.id = v.target WHERE v.rating > 0
                 UNION ALL
                 SELECT o.publisher, v.author, v.rating FROM reviews v
                     JOIN hash_origin o ON o.hash = v.target WHERE v.rating > 0",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? as f64))
            })?;
            rows.collect::<rusqlite::Result<_>>()?
        };
        // Une voix par auteur et par partageur : la moyenne de ses notes.
        let mut voices: HashMap<(String, String), (f64, u32)> = HashMap::new();
        for (publisher, author, rating) in votes {
            if publisher.eq_ignore_ascii_case(&author) {
                continue;
            }
            let e = voices.entry((publisher, author)).or_default();
            e.0 += rating;
            e.1 += 1;
        }
        // Confiance : partageurs que j'ai bien notés.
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
                // Par l'index des clés : ne lit que les fiches de ce partageur.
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

    /// Réputation d'un partageur ; « nouveau » s'il n'a pas encore d'avis.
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

/// Condition SQL : la fiche `f` vient d'un partageur dont le score est au
/// plus `?`. Ne lit que des identifiants (index couvrant).
pub(super) const BELOW_SQL: &str = "f.id IN (SELECT id FROM fiches_reputation WHERE score <= ?)";

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::fiche::{Category, Fiche, FicheBody, FORMAT_VERSION};
    use veldra_core::review::{Review, ReviewBody, REVIEW_VERSION};
    use veldra_core::Identity;

    use super::*;
    use crate::catalogue::SearchQuery;

    const NOW: u64 = 10_000_000;

    fn fiche(id: &Identity, title: &str) -> Fiche {
        FicheBody {
            version: FORMAT_VERSION,
            category: Category::Film,
            title: title.into(),
            year: Some(2020),
            description: String::new(),
            tags: Vec::new(),
            details: BTreeMap::new(),
            external_ids: BTreeMap::from([("archive_org".to_owned(), title.to_owned())]),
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
    fn un_partageur_sans_avis_est_nouveau() {
        let c = Catalogue::in_memory().unwrap();
        let p = Identity::generate();
        c.insert(&fiche(&p, "A"), "pair").unwrap();
        assert_eq!(rank_of(&c, &p), "nouveau");
    }

    #[test]
    fn mes_notes_et_celles_de_confiance_comptent() {
        let c = Catalogue::in_memory().unwrap();
        let (good, bad, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let g = fiche(&good, "Bon");
        let b = fiche(&bad, "Piège");
        c.insert(&g, "pair").unwrap();
        c.insert(&b, "pair").unwrap();
        c.insert_review(&review(&g.id(), &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &good), "fiable");
        // Ma note seule à 1 étoile suffit à le classer « piégé ».
        c.insert_review(&review(&b.id(), &me, 1), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &bad), "pieges");
    }

    #[test]
    fn les_cles_neuves_ne_suffisent_pas_a_couler_un_partageur() {
        let c = Catalogue::in_memory().unwrap();
        let victim = Identity::generate();
        let f = fiche(&victim, "Honnête");
        c.insert(&f, "pair").unwrap();
        // Cent fausses clés toutes neuves mettent une étoile.
        for _ in 0..100 {
            let sybil = Identity::generate();
            assert_eq!(
                c.insert_review(&review(&f.id(), &sybil, 1), NOW, false),
                Ok(true)
            );
        }
        // Au pire « douteux » (rangé plus bas), jamais caché par défaut.
        assert_eq!(rank_of(&c, &victim), "douteux");
        let rep = c.reputation_of(&victim.public_key_hex()).unwrap();
        assert!(rep.score > BAD, "{rep:?}");
        assert_eq!(rep.reviewers, 100);
    }

    #[test]
    fn une_voix_par_auteur_et_par_partageur() {
        let c = Catalogue::in_memory().unwrap();
        let (p, me) = (Identity::generate(), Identity::generate());
        for i in 0..5 {
            let f = fiche(&p, &format!("F{i}"));
            c.insert(&f, "pair").unwrap();
            c.insert_review(&review(&f.id(), &me, 1), NOW, true)
                .unwrap();
        }
        c.refresh_reputation(NOW).unwrap();
        assert_eq!(c.reputation_of(&p.public_key_hex()).unwrap().reviewers, 1);
    }

    #[test]
    fn la_confiance_passe_par_mes_bonnes_notes() {
        let c = Catalogue::in_memory().unwrap();
        let (friend, target, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let ff = fiche(&friend, "Ami");
        let tf = fiche(&target, "Cible");
        c.insert(&ff, "pair").unwrap();
        c.insert(&tf, "pair").unwrap();
        // L'ami seul, clé neuve : douteux à peine (une étoile, poids 0,25).
        c.insert_review(&review(&tf.id(), &friend, 1), NOW, false)
            .unwrap();
        assert_eq!(rank_of(&c, &target), "nouveau");
        // J'ai bien noté l'ami : sa voix compte pleinement.
        c.insert_review(&review(&ff.id(), &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &target), "douteux");
    }

    #[test]
    fn fiches_mal_notees_rangees_en_bas_ou_cachees() {
        let c = Catalogue::in_memory().unwrap();
        let (good, bad, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        // Le piège arrive en dernier : il serait en tête des ajouts récents.
        let g1 = fiche(&good, "Bon 1");
        c.insert(&g1, "pair").unwrap();
        c.insert(&fiche(&good, "Bon 2"), "pair").unwrap();
        let b = fiche(&bad, "Piège");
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
        // Douteux : rangé en bas, pas caché au seuil « pièges ».
        assert_eq!(listed(&c, Some(BAD)), ["Bon 2", "Bon 1", "Piège"]);
        // Pagination : la deuxième page commence où finit la première.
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
        // Caché au seuil « douteux », et plus compté.
        let found = c
            .search(&SearchQuery {
                limit: 50,
                hide_publishers: Some(DOUBTFUL),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(found.total, 2);
        assert_eq!(found.items.len(), 2);
        // La fiche du piège porte son rang dans la grille.
        let all = c
            .search(&SearchQuery {
                limit: 50,
                ..Default::default()
            })
            .unwrap();
        let p = all.items.iter().find(|f| f.title == "Piège").unwrap();
        assert_eq!(p.publisher_rank, Some("douteux"));
        // Une nouvelle fiche du même partageur prend son rang tout de suite.
        c.insert(&fiche(&bad, "Piège 2"), "pair").unwrap();
        assert_eq!(listed(&c, Some(DOUBTFUL)).len(), 2);
    }

    #[test]
    fn le_seuil_du_declencheur_suit_douteux() {
        // Le déclencheur d'insertion écrit -0.4 en dur : il doit suivre DOUBTFUL.
        assert_eq!(DOUBTFUL, -0.4);
    }

    #[test]
    fn republier_le_torrent_d_un_autre_ne_vole_ni_notes_ni_confiance() {
        let c = Catalogue::in_memory().unwrap();
        let (honest, thief, me) = (
            Identity::generate(),
            Identity::generate(),
            Identity::generate(),
        );
        let magnet = format!("magnet:?xt=urn:btih:{}", "ab".repeat(20));
        let with_magnet = |id: &Identity, title: &str| {
            let mut body = fiche(id, title).body;
            body.magnet = Some(magnet.clone());
            body.sign(id).unwrap()
        };
        let original = with_magnet(&honest, "Original");
        c.insert(&original, "pair").unwrap();
        let copy = with_magnet(&thief, "Copie");
        c.insert(&copy, "pair").unwrap();
        // L'original est refait (nouvelle ligne) : il reste le premier.
        c.insert(&original, "pair").unwrap();
        let target = c.review_target(&original.id()).unwrap().unwrap();
        assert_ne!(target, original.id(), "l'avis vise le torrent");
        c.insert_review(&review(&target, &me, 5), NOW, true)
            .unwrap();
        assert_eq!(rank_of(&c, &honest), "fiable");
        // Le voleur n'en profite pas.
        assert_eq!(rank_of(&c, &thief), "nouveau");
    }

    #[test]
    fn les_cles_a_tampon_sont_bornees() {
        let c = Catalogue::in_memory().unwrap();
        let victim = Identity::generate();
        let f = fiche(&victim, "Honnête");
        c.insert(&f, "pair").unwrap();
        for _ in 0..20 {
            let sybil = Identity::generate();
            let key = sybil.public_key_hex();
            // Tampon « payé » (écrit directement : le calcul serait long).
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
        // Poids borné à 3 : -6 / (3 + 2) = -1,2. Piège, mais pas pire que
        // trois auteurs de confiance d'accord entre eux.
        assert!((rep.score - -1.2).abs() < 0.01, "{rep:?}");
    }
}
