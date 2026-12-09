//! Fiches d'une œuvre (série ou film TMDB), lues par l'index des œuvres :
//! suivi des séries, saisons à compléter, demandes, doublons.

use rusqlite::OptionalExtension;
use serde::Serialize;

use super::Catalogue;

/// Une fiche d'une œuvre, avec le nom de son torrent.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WorkListing {
    pub id: String,
    pub title: String,
    /// Nom du torrent (minuscules), ou le titre à défaut.
    pub name: String,
    pub published_at: u64,
    pub size_bytes: u64,
    pub has_image: bool,
}

/// Fiches gardées au plus par œuvre (une série très partagée en a des centaines).
const MAX_PER_WORK: u32 = 2000;

impl Catalogue {
    /// Fiches d'une œuvre, les plus récentes d'abord.
    pub fn work_listings(&self, work: &str) -> rusqlite::Result<Vec<WorkListing>> {
        let mut stmt = self.db.prepare_cached(
            "SELECT f.id, f.title, coalesce(s.name, lower(f.title)), f.published_at,
                    f.size_bytes, f.has_image
             FROM fiche_works w
             JOIN fiches f ON f.id = w.id
             LEFT JOIN fiche_search s ON s.id = f.id
             WHERE w.work = ?1
             ORDER BY f.published_at DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(rusqlite::params![work, MAX_PER_WORK], |r| {
            Ok(WorkListing {
                id: r.get(0)?,
                title: r.get(1)?,
                name: r.get(2)?,
                published_at: r.get::<_, i64>(3)?.max(0) as u64,
                size_bytes: r.get::<_, i64>(4)?.max(0) as u64,
                has_image: r.get(5)?,
            })
        })?;
        rows.collect()
    }

    /// Une fiche de l'œuvre, de préférence avec une image (pour l'affiche).
    pub fn work_cover(&self, work: &str) -> rusqlite::Result<Option<String>> {
        self.db
            .query_row(
                "SELECT f.id FROM fiche_works w JOIN fiches f ON f.id = w.id
                 WHERE w.work = ?1 ORDER BY f.has_image DESC, f.published_at DESC LIMIT 1",
                [work],
                |r| r.get(0),
            )
            .optional()
    }

    /// Titre et catégorie d'une fiche.
    pub fn title_of(&self, id: &str) -> rusqlite::Result<Option<(String, String)>> {
        self.db
            .query_row(
                "SELECT title, category FROM fiches WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use super::*;

    pub fn series(
        id: &Identity,
        title: &str,
        tmdb: &str,
        at: u64,
    ) -> veldra_core::listing::Listing {
        ListingBody {
            version: FORMAT_VERSION,
            category: Category::Series,
            title: title.into(),
            year: Some(2021),
            description: String::new(),
            tags: Vec::new(),
            details: BTreeMap::from([("torrent".into(), format!("{title}.1080p.WEB"))]),
            external_ids: BTreeMap::from([
                ("tmdb".to_owned(), tmdb.to_owned()),
                ("archive_org".to_owned(), title.to_owned()),
            ]),
            size_bytes: 10,
            magnet: Some(format!(
                "magnet:?xt=urn:btih:{}",
                hex::encode(sha1_smol::Sha1::from(title).digest().bytes())
            )),
            image_hex: None,
            licence: String::new(),
            publisher: id.public_key_hex(),
            publisher_name: "x".into(),
            published_at: at,
        }
        .sign(id)
        .unwrap()
    }

    #[test]
    fn listings_of_a_work_and_fingerprint() {
        let c = Catalogue::in_memory().unwrap();
        let id = Identity::generate();
        let a = series(&id, "Lupin S01E01", "96677", 1);
        c.insert(&a, "src1").unwrap();
        c.insert(&series(&id, "Lupin S01E02", "96677", 2), "src1")
            .unwrap();
        c.insert(&series(&id, "Autre S01E01", "1", 3), "src1")
            .unwrap();
        let list = c.work_listings("tv:96677").unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "lupin s01e02.1080p.web");
        assert!(c.work_cover("tv:96677").unwrap().is_some());
        let hash = crate::catalogue::hashes::btih(a.body.magnet.as_deref().unwrap()).unwrap();
        assert_eq!(c.by_hash(&hash).unwrap(), Some(a.id()));
        assert_eq!(c.by_hash(&hash.to_uppercase()).unwrap(), Some(a.id()));
        assert!(c.magnet_of(&a.id()).unwrap().is_some());
        assert_eq!(c.category_of_hash(&hash).unwrap().as_deref(), Some("serie"));
        assert_eq!(c.category_of_hash(&"0".repeat(40)).unwrap(), None);
    }

    /// Une fausse fiche « Logiciel » publiée par un pair pour la même
    /// empreinte ne fait pas taire l'alerte des exécutables.
    #[test]
    fn strictest_category_for_a_fingerprint() {
        let c = Catalogue::in_memory().unwrap();
        let film = series(&Identity::generate(), "Piege S01E01", "1", 1);
        let mut fake = film.body.clone();
        fake.category = Category::Software;
        fake.title = "Faux logiciel".into();
        let pair = Identity::generate();
        fake.publisher = pair.public_key_hex();
        let fake = fake.sign(&pair).unwrap();
        c.insert(&fake, "pair").unwrap();
        let hash = crate::catalogue::hashes::btih(film.body.magnet.as_deref().unwrap()).unwrap();
        assert_eq!(
            c.category_of_hash(&hash).unwrap().as_deref(),
            Some("logiciel")
        );
        c.insert(&film, "src1").unwrap();
        assert_eq!(c.category_of_hash(&hash).unwrap().as_deref(), Some("serie"));
    }
}
