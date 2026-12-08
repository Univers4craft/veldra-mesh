//! Index des listes du catalogue, construits en arrière-plan.
//!
//! Les colonnes `adult`, `origin` et `added_at` sont rangées après `json`,
//! qui contient l'image : pour les lire, SQLite parcourt toute la fiche.
//! Les compteurs et la liste du catalogue relisaient ainsi des gigaoctets
//! (20 s à plusieurs minutes sur une grosse base). Ces index leur servent
//! seuls. Les construire relit une fois toute la base (plusieurs minutes) :
//! c'est fait sur une connexion à part, après le démarrage, pour ne jamais
//! bloquer le service. Coupé en route (arrêt du PC), c'est refait au
//! démarrage suivant.

use std::path::{Path, PathBuf};

use rusqlite::Connection;

const INDEXES: &[(&str, &str)] = &[
    (
        "fiches_vue",
        "CREATE INDEX IF NOT EXISTS fiches_vue
             ON fiches(category, adult, added_at, id, origin)",
    ),
    (
        "fiches_par_id",
        "CREATE INDEX IF NOT EXISTS fiches_par_id ON fiches(id, adult, origin)",
    ),
    // Genres (sous-catégories) : les fiches du genre sont retrouvées par
    // leur id, et triées ou filtrées sans relire la fiche (voir `search`).
    (
        "fiches_par_id_tri",
        "CREATE INDEX IF NOT EXISTS fiches_par_id_tri
             ON fiches(id, category, adult, added_at, year, size_bytes, title, origin)",
    ),
    // Comptage des fiches de ce PC par clé (`own_publishers`), refait au
    // début de chaque relevé des pairs. Sans cet index il relisait toute la
    // base (85 s mesurées sur 100 000 fiches) en tenant le catalogue : le
    // serveur de fiches ne répondait plus, et les relais venus relever ce
    // PC n'y apparaissaient pas dans le Maillage.
    (
        "fiches_propres",
        "CREATE INDEX IF NOT EXISTS fiches_propres ON fiches(publisher, origin, demo)",
    ),
];

/// Lance la construction des index manquants sur leur propre fil.
pub fn build_in_background(path: &Path) {
    let path = path.to_owned();
    let _ = std::thread::Builder::new()
        .name("index-catalogue".into())
        .spawn(move || {
            if let Err(e) = build(&path) {
                eprintln!("index du catalogue : {e}");
            }
        });
}

fn build(path: &PathBuf) -> rusqlite::Result<()> {
    let db = Connection::open(path)?;
    // L'import ou un pair peut écrire en même temps : on attend son tour.
    db.busy_timeout(std::time::Duration::from_secs(120))?;
    let mut built = false;
    for (name, sql) in INDEXES {
        let exists: bool = db.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
            [name],
            |r| r.get(0),
        )?;
        if exists {
            continue;
        }
        let start = std::time::Instant::now();
        db.execute_batch(sql)?;
        eprintln!(
            "index du catalogue {name} construit en {} s",
            start.elapsed().as_secs()
        );
        built = true;
    }
    if built {
        // Statistiques rapides (échantillon) : sans elles, SQLite ne choisit
        // pas toujours les nouveaux index.
        db.execute_batch("PRAGMA analysis_limit = 1000; ANALYZE fiches;")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalogue::Catalogue;

    #[test]
    fn construit_les_index_une_fois() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        build(&path).unwrap();
        build(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        for (name, _) in INDEXES {
            let n: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [name],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(n, 1, "{name}");
        }
    }

    /// Page d'un genre : choisie sur les index seuls, quel que soit le tri.
    #[test]
    fn page_d_un_genre_sans_lire_les_fiches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        build(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        for order in [
            "f.added_at DESC, f.rowid DESC",
            "f.title COLLATE NOCASE ASC",
            "f.year IS NULL, f.year DESC, f.title COLLATE NOCASE",
            "f.size_bytes DESC",
        ] {
            let sql = format!(
                "EXPLAIN QUERY PLAN SELECT f.rowid FROM fiches f
                 WHERE f.adult = 0 AND +f.category = 'film'
                   AND f.id IN (SELECT id FROM fiche_genres WHERE genre = 'drame')
                 ORDER BY {order} LIMIT 48 OFFSET 96"
            );
            let plan: Vec<String> = db
                .prepare(&sql)
                .unwrap()
                .query_map([], |r| r.get::<_, String>(3))
                .unwrap()
                .map(Result::unwrap)
                .collect();
            assert!(
                plan.iter()
                    .any(|p| p.contains("COVERING INDEX fiches_par_id_tri")),
                "{order} : {plan:?}"
            );
        }
    }

    #[test]
    fn comptage_par_cle_sans_lire_les_fiches() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        build(&path).unwrap();
        let db = Connection::open(&path).unwrap();
        let plan: Vec<String> = db
            .prepare(
                "EXPLAIN QUERY PLAN SELECT publisher, COUNT(*) FROM fiches
                 WHERE origin != 'pair' AND demo = 0 GROUP BY publisher",
            )
            .unwrap()
            .query_map([], |r| r.get::<_, String>(3))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan.iter()
                .any(|p| p.contains("COVERING INDEX fiches_propres")),
            "{plan:?}"
        );
    }
}
