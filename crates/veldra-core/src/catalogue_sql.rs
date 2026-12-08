//! Conditions SQL du catalogue partagées par le service et par la lecture
//! de secours de la fenêtre (quand le service redémarre) : les deux
//! montrent ainsi les mêmes fiches et les mêmes nombres. Elles portent sur
//! une fiche `f` de la table `fiches`.

/// Torrents morts, cachés jusqu'à ce qu'on les revoie (vue `hidden_fiches`).
pub const HIDE_DEAD: &str = "f.id NOT IN (SELECT id FROM hidden_fiches)";

/// Sources vues pour la fiche `x` (0 si jamais relevée).
macro_rules! peers_of {
    ($x:literal) => {
        concat!(
            "coalesce((SELECT max(t.peers) FROM fiche_hashes h JOIN torrent_health t ON t.hash = h.hash WHERE h.id = ",
            $x,
            ".id), 0)"
        )
    };
}

/// Fiches `g` qui sont une copie de `f` (même nom de torrent, même taille),
/// encore affichées. À compléter par une condition sur `g`.
pub const SAME_AS_F: &str = "SELECT 1 FROM fiches g JOIN fiche_search gs ON gs.id = g.id
     WHERE f.size_bytes > 0 AND g.size_bytes = f.size_bytes AND g.id != f.id
       AND gs.name != '' AND gs.name = (SELECT name FROM fiche_search WHERE id = f.id)
       AND g.id NOT IN (SELECT id FROM hidden_fiches)";

/// `f` n'est pas une copie moins bonne qu'une autre (moins de sources, puis
/// plus récente). Prend un paramètre : le seuil des partageurs douteux
/// (`DOUBTFUL`), dont les copies ne comptent pas.
pub fn hide_lesser() -> String {
    format!(
        "NOT EXISTS ({SAME_AS_F}
           AND g.id NOT IN (SELECT id FROM fiches_reputation WHERE score <= ?)
           AND ({pg} > {pf} OR ({pg} = {pf} AND (g.added_at < f.added_at
                OR (g.added_at = f.added_at AND g.id < f.id)))))",
        pg = peers_of!("g"),
        pf = peers_of!("f"),
    )
}

/// Seuils de réputation d'un partageur (score de −2 à +2).
pub const DOUBTFUL: f64 = -0.4;
pub const BAD: f64 = -1.0;

/// `f` vient d'un partageur dont le score est au plus le paramètre.
pub const BELOW_SQL: &str = "f.id IN (SELECT id FROM fiches_reputation WHERE score <= ?)";

/// Seuil sous lequel les fiches sont cachées, d'après le réglage
/// `hide_publishers` : « jamais », « pieges » ou « douteux ».
pub fn hide_threshold(setting: &str) -> Option<f64> {
    match setting {
        "douteux" => Some(DOUBTFUL),
        "pieges" => Some(BAD),
        _ => None,
    }
}
