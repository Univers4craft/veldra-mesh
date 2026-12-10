//! Health of the catalogue's torrents: alive or dead, according to the DHT.
//!
//! Each PC probes a few torrents at a time (see
//! `crate::health`) and shares its probes with the other Veldra nodes. An
//! "alive" probe from a peer is enough to keep a listing displayed; a
//! "dead" probe from a peer never hides anything: it only moves
//! that torrent to the front of our own probes. A listing is hidden (not
//! deleted) when the last probe of this PC found no source and
//! nobody has seen it alive since `GRACE`: either after two empty
//! probes, or `GRACE` after a single one. It reappears as soon as it is seen
//! alive again.
//!
//! Archive.org listings (always served by their servers) and those
//! of the user are never hidden.

use rusqlite::{params, OptionalExtension};

use super::Catalogue;

/// Delay without any source seen before hiding a listing: one hour, so
/// that the catalogue does not show empty torrents for long (it comes back
/// as soon as a source reappears).
pub const GRACE: u64 = 3600;
/// Probes of this PC without any source before hiding (a DHT probe can
/// miss the peers once).
const MISSES: u32 = 2;
/// Seen alive less than this ago (by us or a peer): no need to probe.
pub const FRESH: u64 = 24 * 3600;
/// Number of sources announced by a peer above which it is capped (a
/// malicious peer must not get "4 billion sources" displayed).
const MAX_REPORTED: u32 = 10_000;
/// After a first empty probe, we recheck after an hour.
const CONFIRM_AFTER: u64 = 3600;
/// A hidden listing is probed again twice a day.
const RECHECK_HIDDEN: u64 = 12 * 3600;

/// Probe shared with the other Veldra nodes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Observation {
    /// Torrent fingerprint (40 lowercase hexadecimal characters).
    pub h: String,
    /// Sources seen on the DHT.
    pub n: u32,
    /// Date of the probe (seconds).
    pub t: u64,
}

/// Health of a torrent as the listing displays it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ListingHealth {
    /// Sources seen on the DHT at the last probe, ours or that of a
    /// peer if more recent.
    pub peers: u32,
    /// Date of the last probe (0: never probed, only reported).
    pub checked_at: u64,
    /// Last time it was seen alive (this PC or a peer), 0 if never.
    pub alive_at: u64,
    /// `peers` and `checked_at` come from the probe of another Veldra node.
    pub by_peer: bool,
}

impl Catalogue {
    /// Last known probe of a listing's torrent, if there is one.
    pub fn health_of(&self, id: &str) -> Option<ListingHealth> {
        self.db
            .query_row(
                "SELECT t.peers, t.checked_at, t.alive_at, t.reported_peers, t.reported_at
                 FROM fiche_hashes h
                 JOIN torrent_health t ON t.hash = h.hash
                 WHERE h.id = ?1
                 ORDER BY max(t.checked_at, t.reported_at) DESC LIMIT 1",
                [id],
                |r| {
                    let peers: u32 = r.get(0)?;
                    let checked_at = r.get::<_, i64>(1)?.max(0) as u64;
                    let reported: u32 = r.get(3)?;
                    let reported_at = r.get::<_, i64>(4)?.max(0) as u64;
                    // Listing from another sharer: this PC does not probe it
                    // as long as a peer saw it alive recently (`FRESH`).
                    // We then show that peer's source count.
                    // A peer can announce any number: our
                    // own probe always comes first, unless it is older than
                    // `FRESH` compared to the peer's.
                    let by_peer = reported > 0
                        && reported_at > checked_at
                        && (checked_at == 0 || reported_at > checked_at + FRESH);
                    let (peers, checked_at) = if by_peer {
                        (reported, reported_at)
                    } else {
                        (peers, checked_at)
                    };
                    Ok(ListingHealth {
                        peers,
                        checked_at,
                        alive_at: r.get::<_, i64>(2)?.max(0) as u64,
                        by_peer,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
            .filter(|h| h.checked_at > 0 || h.alive_at > 0)
    }

    pub(super) fn init_health(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS torrent_health (
                 hash TEXT PRIMARY KEY,
                 alive_at INTEGER NOT NULL DEFAULT 0,
                 checked_at INTEGER NOT NULL DEFAULT 0,
                 peers INTEGER NOT NULL DEFAULT 0,
                 misses INTEGER NOT NULL DEFAULT 0,
                 reported_dead_at INTEGER NOT NULL DEFAULT 0,
                 hidden INTEGER NOT NULL DEFAULT 0,
                 reported_peers INTEGER NOT NULL DEFAULT 0,
                 reported_at INTEGER NOT NULL DEFAULT 0
             ) WITHOUT ROWID;
             CREATE INDEX IF NOT EXISTS torrent_health_checked ON torrent_health(checked_at);
             CREATE INDEX IF NOT EXISTS torrent_health_hidden ON torrent_health(hidden);
             CREATE VIEW IF NOT EXISTS hidden_fiches AS
                 SELECT h.id FROM torrent_health t
                 JOIN fiche_hashes h ON h.hash = t.hash
                 JOIN fiches f ON f.id = h.id
                 WHERE t.hidden = 1 AND f.origin NOT IN ('archive', 'moi');",
        )?;
        // Databases created before the peers' source count.
        let _ = self.db.execute(
            "ALTER TABLE torrent_health ADD COLUMN reported_peers INTEGER NOT NULL DEFAULT 0",
            [],
        );
        let _ = self.db.execute(
            "ALTER TABLE torrent_health ADD COLUMN reported_at INTEGER NOT NULL DEFAULT 0",
            [],
        );
        Ok(())
    }

    /// Result of a DHT probe made by this PC.
    pub fn record_check(&self, hash: &str, peers: u32, now: u64) -> rusqlite::Result<()> {
        let alive = peers > 0;
        self.db.execute(
            "INSERT INTO torrent_health (hash, alive_at, checked_at, peers, misses)
             VALUES (?1, CASE WHEN ?3 THEN ?4 ELSE 0 END, ?4, ?2, CASE WHEN ?3 THEN 0 ELSE 1 END)
             ON CONFLICT(hash) DO UPDATE SET
                 alive_at = CASE WHEN ?3 THEN max(alive_at, ?4) ELSE alive_at END,
                 checked_at = ?4,
                 peers = ?2,
                 misses = CASE WHEN ?3 THEN 0 ELSE misses + 1 END",
            params![hash.to_lowercase(), peers, alive, now as i64],
        )?;
        self.refresh_hidden_of(hash, now)
    }

    /// Probe requested from the listing ("Check" button): the person
    /// looked themselves, so an empty probe counts as confirmation. The listing
    /// is hidden immediately, unless someone saw it alive since `GRACE`.
    pub fn record_manual_check(&self, hash: &str, peers: u32, now: u64) -> rusqlite::Result<()> {
        self.record_check(hash, peers, now)?;
        if peers == 0 {
            self.db.execute(
                "UPDATE torrent_health SET misses = max(misses, ?2) WHERE hash = ?1",
                params![hash.to_lowercase(), MISSES],
            )?;
            self.refresh_hidden_of(hash, now)?;
        }
        Ok(())
    }

    /// Torrents of a listing (lowercase fingerprints).
    pub fn listing_torrents(&self, id: &str) -> rusqlite::Result<Vec<String>> {
        let mut stmt = self
            .db
            .prepare_cached("SELECT hash FROM fiche_hashes WHERE id = ?1 ORDER BY hash")?;
        let rows = stmt.query_map([id], |r| r.get(0))?;
        rows.collect()
    }

    /// Can the torrent of this listing be searched on the DHT? Not for the
    /// user's listings, demo listings, nor those tagged
    /// "prive": searching them would tell the DHT we are interested in this torrent
    /// (same rule as `health_todo`, which never probes them).
    pub fn health_checkable(&self, id: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM fiches f
                 WHERE f.id = ?1 AND f.origin != 'moi' AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive'))",
            [id],
            |r| r.get(0),
        )
    }

    /// Is the listing hidden from the catalogue because its torrent is dead?
    pub fn is_hidden(&self, id: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM hidden_fiches WHERE id = ?1)",
            [id],
            |r| r.get(0),
        )
    }

    /// Probes received from a peer. Only those of the catalogue's torrents are
    /// kept, and a date in the future is brought back to now. Returns
    /// the number of listings that reappear.
    pub fn record_reports(&self, list: &[Observation], now: u64) -> rusqlite::Result<usize> {
        let tx = self.db.unchecked_transaction()?;
        let mut back = 0;
        {
            let mut known = tx.prepare_cached("SELECT 1 FROM fiche_hashes WHERE hash = ?1")?;
            let mut alive = tx.prepare_cached(
                "INSERT INTO torrent_health (hash, alive_at, reported_peers, reported_at)
                 VALUES (?1, ?2, ?3, ?2)
                 ON CONFLICT(hash) DO UPDATE SET
                     alive_at = max(alive_at, ?2),
                     reported_peers = CASE WHEN ?2 >= reported_at THEN ?3 ELSE reported_peers END,
                     reported_at = max(reported_at, ?2)",
            )?;
            let mut dead = tx.prepare_cached(
                "INSERT INTO torrent_health (hash, reported_dead_at) VALUES (?1, ?2)
                 ON CONFLICT(hash) DO UPDATE SET reported_dead_at = max(reported_dead_at, ?2)",
            )?;
            let mut unhide = tx.prepare_cached(
                "UPDATE torrent_health SET hidden = 0 WHERE hash = ?1 AND hidden = 1",
            )?;
            for o in list {
                let hash = o.h.to_lowercase();
                if hash.len() != 40 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
                    continue;
                }
                if !known.exists([&hash])? {
                    continue;
                }
                let at = o.t.min(now) as i64;
                if o.n > 0 {
                    alive.execute(params![hash, at, o.n.min(MAX_REPORTED)])?;
                    back += unhide.execute([&hash])?;
                } else {
                    dead.execute(params![hash, at])?;
                }
            }
        }
        tx.commit()?;
        Ok(back)
    }

    fn refresh_hidden_of(&self, hash: &str, now: u64) -> rusqlite::Result<()> {
        self.db.execute(
            &format!("UPDATE torrent_health SET hidden = {HIDDEN} WHERE hash = ?1"),
            params![
                hash.to_lowercase(),
                now.saturating_sub(GRACE) as i64,
                MISSES
            ],
        )?;
        Ok(())
    }

    /// Recomputes all hidden listings (the grace period also passes
    /// without a new probe). Returns the number of changes.
    pub fn refresh_hidden(&self, now: u64) -> rusqlite::Result<usize> {
        self.db.execute(
            &format!("UPDATE torrent_health SET hidden = {HIDDEN} WHERE hidden != {HIDDEN}"),
            params![
                rusqlite::types::Null,
                now.saturating_sub(GRACE) as i64,
                MISSES
            ],
        )
    }

    /// Torrents to probe by this PC, the most useful first: those a peer
    /// says are dead, those to confirm after an empty probe, hidden listings
    /// (to bring them back), then those nobody has news of.
    pub fn health_todo(&self, now: u64, limit: u32) -> rusqlite::Result<Vec<String>> {
        let now = now as i64;
        let mut stmt = self.db.prepare_cached(
            "SELECT hash FROM (
                 SELECT h.hash AS hash, coalesce(t.checked_at, 0) AS checked,
                   CASE
                     WHEN t.hash IS NULL THEN 3
                     WHEN t.reported_dead_at > max(t.alive_at, t.checked_at)
                          AND t.alive_at < ?1 - ?2 THEN 0
                     WHEN t.misses > 0 AND t.hidden = 0 AND t.checked_at < ?1 - ?3 THEN 1
                     WHEN t.hidden = 1 AND t.checked_at < ?1 - ?4 THEN 2
                     WHEN t.alive_at < ?1 - ?5 AND t.checked_at < ?1 - ?5 THEN 3
                   END AS rank
                 FROM fiche_hashes h
                 JOIN fiches f ON f.id = h.id
                 LEFT JOIN torrent_health t ON t.hash = h.hash
                 WHERE f.origin NOT IN ('archive', 'moi') AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive')
             )
             WHERE rank IS NOT NULL
             GROUP BY hash
             ORDER BY min(rank), min(checked)
             LIMIT ?6",
        )?;
        let rows = stmt.query_map(
            params![
                now,
                GRACE as i64,
                CONFIRM_AFTER as i64,
                RECHECK_HIDDEN as i64,
                FRESH as i64,
                limit
            ],
            |r| r.get(0),
        )?;
        rows.collect()
    }

    /// Probes made by this PC after `after`, for the other Veldra nodes.
    /// Only those of the torrents of transmissible listings (same rule as
    /// the public search: no demo, no "prive" tag): a hash read
    /// in a .torrent folder without a public listing never leaves here.
    pub fn own_checks_since(&self, after: u64, limit: u32) -> rusqlite::Result<Vec<Observation>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT t.hash, t.peers, t.checked_at FROM torrent_health t
             WHERE t.checked_at > ?1
               AND EXISTS (
                 SELECT 1 FROM fiche_hashes h JOIN fiches f ON f.id = h.id
                 WHERE h.hash = t.hash AND f.demo = 0
                   AND NOT EXISTS (SELECT 1 FROM json_each(f.json, '$.tags')
                                   WHERE value = 'prive'))
             ORDER BY t.checked_at ASC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![after as i64, limit], |r| {
            Ok(Observation {
                h: r.get(0)?,
                n: r.get(1)?,
                t: r.get::<_, i64>(2)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }

    /// True if this torrent was seen alive (by this PC or a peer) less than
    /// `max_age` seconds ago.
    pub fn seen_alive_within(&self, hash: &str, max_age: u64, now: u64) -> bool {
        self.db
            .query_row(
                "SELECT alive_at FROM torrent_health WHERE hash = ?1",
                [hash.to_lowercase()],
                |r| r.get::<_, i64>(0),
            )
            .optional()
            .ok()
            .flatten()
            .is_some_and(|at| at > 0 && (at as u64) + max_age >= now)
    }

    /// Number of listings hidden because their torrent is dead.
    pub fn hidden_count(&self) -> rusqlite::Result<u32> {
        self.db
            .query_row("SELECT COUNT(*) FROM hidden_fiches", [], |r| r.get(0))
    }
}

/// "Hidden" condition (parameters: ?2 = now minus the grace,
/// ?3 = empty probes required): last probe empty, nobody has seen it
/// alive since the grace, and the emptiness is confirmed or has lasted since the grace.
const HIDDEN: &str = "(misses > 0 AND checked_at >= alive_at AND alive_at < ?2
     AND (misses >= ?3 OR checked_at < ?2))";

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::SearchQuery;

    const NOW: u64 = 2_000_000_000;

    /// Test catalogue with a listing received from a peer, which has a torrent.
    fn setup() -> (Catalogue, String, String) {
        let c = Catalogue::in_memory().unwrap();
        crate::testdata::seed(&c).unwrap();
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let hash = "0123456789abcdef0123456789abcdef01234567".to_owned();
        let mut body = sample.body.clone();
        body.title = "Zorglubesque essai".into();
        body.magnet = Some(format!("magnet:?xt=urn:btih:{hash}"));
        body.publisher = key.public_key_hex();
        let listing = body.sign(&key).unwrap();
        c.insert(&listing, "pair").unwrap();
        (c, hash, listing.id())
    }

    fn visible(c: &Catalogue, id: &str) -> bool {
        let found = c
            .search(&SearchQuery {
                query: "zorglubesque".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        found.items.iter().any(|f| f.id == id)
    }

    #[test]
    fn listing_shows_the_latest_probe() {
        let (c, hash, id) = setup();
        assert_eq!(c.get(&id).unwrap().unwrap().health, None);
        c.record_check(&hash, 7, NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.checked_at, h.alive_at), (7, NOW, NOW));
    }

    #[test]
    fn others_listing_shows_sources_seen_by_a_peer() {
        let (c, hash, id) = setup();
        let obs = |n, t| Observation {
            h: hash.clone(),
            n,
            t,
        };
        c.record_reports(&[obs(12, NOW - 60)], NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!(
            (h.peers, h.checked_at, h.alive_at),
            (12, NOW - 60, NOW - 60)
        );
        assert!(h.by_peer);
        // An older probe from another peer does not replace the count.
        c.record_reports(&[obs(3, NOW - 600)], NOW).unwrap();
        assert_eq!(c.get(&id).unwrap().unwrap().health.unwrap().peers, 12);
        // Our own, more recent probe wins.
        c.record_check(&hash, 5, NOW).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.checked_at, h.by_peer), (5, NOW, false));
        // A peer just after does not replace our recent probe...
        c.record_reports(&[obs(9, NOW + 10)], NOW + 20).unwrap();
        assert_eq!(c.get(&id).unwrap().unwrap().health.unwrap().peers, 5);
        // ... only when ours is too old, and the count is capped.
        let later = NOW + FRESH + 10;
        c.record_reports(&[obs(u32::MAX, later)], later).unwrap();
        let h = c.get(&id).unwrap().unwrap().health.unwrap();
        assert_eq!((h.peers, h.by_peer), (MAX_REPORTED, true));
    }

    #[test]
    fn personal_or_private_listings_never_looked_up_on_dht() {
        let (c, _, id) = setup();
        assert!(c.health_checkable(&id).unwrap());
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let mut body = sample.body.clone();
        body.title = "Ma fiche à moi".into();
        body.magnet = Some("magnet:?xt=urn:btih:89abcdef0123456789abcdef0123456789abcdef".into());
        body.publisher = key.public_key_hex();
        let mine = body.clone().sign(&key).unwrap();
        c.insert(&mine, "moi").unwrap();
        assert!(!c.health_checkable(&mine.id()).unwrap());
        body.title = "Fiche privée".into();
        body.tags = vec!["prive".into()];
        let private = body.sign(&key).unwrap();
        c.insert(&private, "pair").unwrap();
        assert!(!c.health_checkable(&private.id()).unwrap());
        assert!(!c.health_checkable("inconnue").unwrap());
    }

    #[test]
    fn two_empty_probes_hide_then_a_live_peer_brings_back() {
        let (c, hash, id) = setup();
        assert!(visible(&c, &id));
        c.record_check(&hash, 0, NOW).unwrap();
        assert!(visible(&c, &id), "un seul relevé vide ne suffit pas");
        c.record_check(&hash, 0, NOW + 3600).unwrap();
        assert!(!visible(&c, &id));
        assert_eq!(c.hidden_count().unwrap(), 1);
        // The listing stays directly openable.
        assert!(c.get(&id).unwrap().is_some());
        let back = c
            .record_reports(
                &[Observation {
                    h: hash.clone(),
                    n: 3,
                    t: NOW + 7200,
                }],
                NOW + 7200,
            )
            .unwrap();
        assert_eq!(back, 1);
        assert!(visible(&c, &id));
    }

    #[test]
    fn requested_empty_check_hides_immediately() {
        let (c, hash, id) = setup();
        assert_eq!(c.listing_torrents(&id).unwrap(), vec![hash.clone()]);
        c.record_manual_check(&hash, 0, NOW).unwrap();
        assert!(!visible(&c, &id));
        assert!(c.is_hidden(&id).unwrap());
        c.record_manual_check(&hash, 4, NOW + 60).unwrap();
        assert!(visible(&c, &id));
        assert!(!c.is_hidden(&id).unwrap());
    }

    #[test]
    fn empty_check_keeps_recently_alive_listing_during_grace() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 3, NOW).unwrap();
        c.record_manual_check(&hash, 0, NOW + 1800).unwrap();
        assert!(visible(&c, &id));
        assert!(!c.is_hidden(&id).unwrap());
    }

    #[test]
    fn single_empty_probe_hides_after_an_hour() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 0, NOW).unwrap();
        c.refresh_hidden(NOW + GRACE - 60).unwrap();
        assert!(visible(&c, &id), "moins d'une heure : encore affichée");
        c.refresh_hidden(NOW + GRACE + 60).unwrap();
        assert!(!visible(&c, &id), "une heure sans source : retirée");
        assert!(c.get(&id).unwrap().is_some(), "retirée, pas supprimée");
    }

    #[test]
    fn peer_reporting_dead_hides_nothing_but_goes_first() {
        let (c, hash, id) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 0,
                t: NOW,
            }],
            NOW,
        )
        .unwrap();
        c.refresh_hidden(NOW).unwrap();
        assert!(visible(&c, &id));
        assert_eq!(c.health_todo(NOW, 1).unwrap(), vec![hash]);
    }

    #[test]
    fn recently_seen_alive_torrent_stays_shown_during_grace() {
        let (c, hash, id) = setup();
        c.record_check(&hash, 4, NOW).unwrap();
        c.record_check(&hash, 0, NOW + 60).unwrap();
        c.record_check(&hash, 0, NOW + 1800).unwrap();
        assert!(visible(&c, &id));
        // Grace period over, no news: hidden.
        c.refresh_hidden(NOW + GRACE + 1).unwrap();
        assert!(!visible(&c, &id));
    }

    #[test]
    fn unknown_or_malformed_probes_are_ignored() {
        let (c, _, _) = setup();
        let n = c
            .record_reports(
                &[
                    Observation {
                        h: "ab".repeat(20),
                        n: 1,
                        t: NOW,
                    },
                    Observation {
                        h: "pas une empreinte".into(),
                        n: 1,
                        t: NOW,
                    },
                ],
                NOW,
            )
            .unwrap();
        assert_eq!(n, 0);
        let rows: i64 =
            c.db.query_row("SELECT COUNT(*) FROM torrent_health", [], |r| r.get(0))
                .unwrap();
        assert_eq!(rows, 0);
    }

    #[test]
    fn future_date_is_clamped_to_now() {
        let (c, hash, _) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 1,
                t: NOW * 2,
            }],
            NOW,
        )
        .unwrap();
        assert!(c.seen_alive_within(&hash, 0, NOW));
        assert!(!c.seen_alive_within(&hash, 10, NOW + 11));
    }

    #[test]
    fn we_only_share_our_probes() {
        let (c, hash, _) = setup();
        c.record_reports(
            &[Observation {
                h: hash.clone(),
                n: 1,
                t: NOW,
            }],
            NOW,
        )
        .unwrap();
        assert!(c.own_checks_since(0, 10).unwrap().is_empty());
        c.record_check(&hash, 2, NOW + 1).unwrap();
        assert_eq!(
            c.own_checks_since(0, 10).unwrap(),
            vec![Observation {
                h: hash,
                n: 2,
                t: NOW + 1
            }]
        );
    }

    #[test]
    fn private_or_listingless_torrents_are_neither_shared_nor_probed() {
        let (c, _, _) = setup();
        // A torrent read in a folder, without a listing in the catalogue.
        let orphan = "fedcba9876543210fedcba9876543210fedcba98".to_owned();
        c.record_check(&orphan, 3, NOW).unwrap();
        // A private listing received from a peer.
        let (_, sample) = c.since(0, 1).unwrap().remove(0);
        let key = veldra_core::Identity::generate();
        let private = "1111111111111111111111111111111111111111".to_owned();
        let mut body = sample.body.clone();
        body.title = "Fiche privée".into();
        body.magnet = Some(format!("magnet:?xt=urn:btih:{private}"));
        body.publisher = key.public_key_hex();
        body.tags.push(crate::import::PRIVATE_TAG.into());
        c.insert(&body.sign(&key).unwrap(), "pair").unwrap();
        assert!(!c.health_todo(NOW, 100).unwrap().contains(&private));
        c.record_check(&private, 2, NOW + 1).unwrap();
        assert!(c.own_checks_since(0, 10).unwrap().is_empty());
    }
}
