//! Index plein texte des fiches (`fiches_fts`). Sa colonne `id` n'est pas
//! indexée : retirer ou modifier une ligne « WHERE id = … » relisait tout
//! l'index, à chaque fiche ajoutée (le gros de la charge pendant un import).
//! Chaque ligne a donc pour numéro (`rowid`) une empreinte de l'identifiant
//! de sa fiche, calculée par `fts_row`, qui la retrouve directement.

use rusqlite::functions::FunctionFlags;
use rusqlite::Connection;

/// Numéro de ligne de l'index pour une fiche : FNV-1a sur 63 bits, stable
/// d'une version à l'autre.
pub fn fts_row(id: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in id.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    (hash & (i64::MAX as u64)) as i64
}

/// Fonction SQL `fts_row(id)`.
pub fn register(db: &Connection) -> rusqlite::Result<()> {
    db.create_scalar_function(
        "fts_row",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(fts_row(&ctx.get::<String>(0).unwrap_or_default())),
    )
}

/// Refait l'index avec ces numéros (une fois, à la mise à jour).
pub fn renumber(db: &Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "BEGIN;
         DROP TABLE IF EXISTS fiches_fts_new;
         CREATE VIRTUAL TABLE fiches_fts_new USING fts5(
             id UNINDEXED, title, body,
             tokenize = 'unicode61 remove_diacritics 2'
         );
         INSERT INTO fiches_fts_new (rowid, id, title, body)
             SELECT fts_row(id), id, title, body FROM fiches_fts
             WHERE id IN (SELECT id FROM fiches) GROUP BY id;
         DROP TABLE fiches_fts;
         ALTER TABLE fiches_fts_new RENAME TO fiches_fts;
         COMMIT;",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_and_positive_number() {
        assert_eq!(fts_row("abc"), fts_row("abc"));
        assert_ne!(fts_row("abc"), fts_row("abd"));
        assert!(fts_row("ffffffffffffffffffffffffffffffff") >= 0);
    }
}

#[cfg(test)]
mod migration_tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use crate::catalogue::{Catalogue, SearchQuery};

    fn listing(id: &Identity, title: &str) -> veldra_core::listing::Listing {
        ListingBody {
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
            publisher_name: "x".into(),
            published_at: 1,
        }
        .sign(id)
        .unwrap()
    }

    fn found(c: &Catalogue, q: &str) -> u32 {
        c.search(&SearchQuery {
            query: q.into(),
            limit: 10,
            ..Default::default()
        })
        .unwrap()
        .total
    }

    /// Une fiche X reçue d'un autre Veldra (étiquette ou genre) reste
    /// cachée tant que le X est masqué : recherche, fiche, image.
    #[test]
    fn listing_x_from_another_veldra_hidden() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let mut tagged = listing(&id, "Alpha").body;
        tagged.tags = vec!["adulte".into()];
        let mut genre = listing(&id, "Beta").body;
        genre.external_ids = BTreeMap::from([("archive_org".to_owned(), "beta".to_owned())]);
        genre.details.insert("genres".into(), "XXX".into());
        let a = tagged.sign(&id).unwrap();
        let b = genre.sign(&id).unwrap();
        c.insert(&a, "pair").unwrap();
        c.insert(&b, "pair").unwrap();
        c.insert(&listing(&id, "Gamma"), "pair").unwrap();
        assert!(c.is_adult(&a.id()).unwrap());
        assert!(c.is_adult(&b.id()).unwrap());
        let shown = |hide| {
            c.search(&SearchQuery {
                hide_adult: hide,
                limit: 10,
                ..Default::default()
            })
            .unwrap()
            .total
        };
        assert_eq!(shown(true), 1);
        assert_eq!(shown(false), 3);
    }

    #[test]
    fn old_index_renumbered() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        let id = Identity::generate();
        {
            let c = Catalogue::open(&path).unwrap();
            c.insert(&listing(&id, "Gladiator"), "src").unwrap();
            c.insert(&listing(&id, "Dune"), "src").unwrap();
            // Index d'une ancienne version : numéros quelconques.
            c.db.execute_batch(
                "DELETE FROM fiches_fts;
                 INSERT INTO fiches_fts (id, title, body)
                     SELECT id, title, '' FROM fiches;
                 PRAGMA user_version = 11;",
            )
            .unwrap();
        }
        let c = Catalogue::open(&path).unwrap();
        assert_eq!(found(&c, "gladiator"), 1);
        let dune = listing(&id, "Dune");
        c.remove_id(&dune.id()).unwrap();
        assert_eq!(found(&c, "dune"), 0);
        let rows: i64 =
            c.db.query_row("SELECT count(*) FROM fiches_fts", [], |r| r.get(0))
                .unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    #[ignore]
    fn import_measurement() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let start = std::time::Instant::now();
        for i in 0..20_000 {
            c.insert(&listing(&id, &format!("Film {i}")), "src")
                .unwrap();
        }
        eprintln!("20 000 fiches : {:?}", start.elapsed());
    }
}
