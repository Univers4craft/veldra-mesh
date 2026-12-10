//! SQL conditions of the catalogue shared by the service and by the fallback
//! read of the window (when the service restarts): both
//! thus show the same listings and the same counts. They apply to
//! a listing `f` of the `fiches` table.

/// Dead torrents, hidden until they are seen again (view `hidden_fiches`).
pub const HIDE_DEAD: &str = "f.id NOT IN (SELECT id FROM hidden_fiches)";

/// Sources seen for listing `x` (0 if never recorded).
macro_rules! peers_of {
    ($x:literal) => {
        concat!(
            "coalesce((SELECT max(t.peers) FROM fiche_hashes h JOIN torrent_health t ON t.hash = h.hash WHERE h.id = ",
            $x,
            ".id), 0)"
        )
    };
}

/// Listings `g` that are a copy of `f` (same torrent name, same size),
/// still displayed. To be completed with a condition on `g`.
pub const SAME_AS_F: &str = "SELECT 1 FROM fiches g JOIN fiche_search gs ON gs.id = g.id
     WHERE f.size_bytes > 0 AND g.size_bytes = f.size_bytes AND g.id != f.id
       AND gs.name != '' AND gs.name = (SELECT name FROM fiche_search WHERE id = f.id)
       AND g.id NOT IN (SELECT id FROM hidden_fiches)";

/// `f` is not a worse copy than another (fewer sources, then
/// more recent). Takes one parameter: the threshold of doubtful sharers
/// (`DOUBTFUL`), whose copies do not count.
///
/// The `CASE` repeats the name test of `SAME_AS_F` on purpose: it makes
/// SQLite compare the sources only for real copies. Without it, the four
/// source subqueries ran for every listing of the same size, before the
/// name test: 2.3 s instead of 0.2 s for a year range sorted by title on
/// 100,000 listings (#200).
pub fn hide_lesser() -> String {
    format!(
        "NOT EXISTS ({SAME_AS_F}
           AND CASE WHEN gs.name = (SELECT name FROM fiche_search WHERE id = f.id) THEN (
             g.id NOT IN (SELECT id FROM fiches_reputation WHERE score <= ?)
             AND ({pg} > {pf} OR ({pg} = {pf} AND (g.added_at < f.added_at
                  OR (g.added_at = f.added_at AND g.id < f.id))))
           ) ELSE 0 END)",
        pg = peers_of!("g"),
        pf = peers_of!("f"),
    )
}

/// Reputation thresholds of a sharer (score from −2 to +2).
pub const DOUBTFUL: f64 = -0.4;
pub const BAD: f64 = -1.0;

/// `f` comes from a sharer whose score is at most the parameter.
pub const BELOW_SQL: &str = "f.id IN (SELECT id FROM fiches_reputation WHERE score <= ?)";

/// Threshold below which listings are hidden, according to the setting
/// `hide_publishers`: "jamais", "pieges" or "douteux".
pub fn hide_threshold(setting: &str) -> Option<f64> {
    match setting {
        "douteux" => Some(DOUBTFUL),
        "pieges" => Some(BAD),
        _ => None,
    }
}
