//! Partageurs masqués : tout ce qu'une clé a publié disparaît du catalogue
//! de ce PC, n'est plus retransmis aux autres et n'est plus accepté.
//!
//! Le masque porte sur la clé de publication, pas sur le pseudo (n'importe
//! qui peut prendre le même). Il reste sur ce PC ; le retirer laisse les
//! fiches revenir aux relevés suivants.

use rusqlite::{params, OptionalExtension};
use serde::Serialize;

use super::{fingerprint_hex, Catalogue};

/// Un partageur masqué, pour Réglages › Catalogue.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Masked {
    pub publisher: String,
    pub publisher_name: String,
    pub publisher_fingerprint: String,
    pub at: u64,
}

pub(super) fn init(db: &rusqlite::Connection) -> rusqlite::Result<()> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS masked_publishers (
             publisher TEXT PRIMARY KEY,
             name TEXT NOT NULL,
             at INTEGER NOT NULL
         );",
    )
}

pub(crate) fn is_key(publisher: &str) -> bool {
    publisher.len() == 64
        && publisher
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

impl Catalogue {
    /// Masque `publisher` et retire ses fiches. Refusé pour une clé qui signe
    /// des fiches de ce PC (ses propres partages ou sources). Renvoie le
    /// nombre de fiches retirées.
    pub fn mask_publisher(&self, publisher: &str, name: &str, now: u64) -> Result<usize, String> {
        if !is_key(publisher) {
            return Err("Partageur inconnu.".into());
        }
        if !self
            .signed_by(publisher)
            .map_err(|e| e.to_string())?
            .is_empty()
        {
            return Err("Ce sont vos propres fiches : elles ne peuvent pas être masquées.".into());
        }
        // Le nom vient de l'appli ; à défaut, celui de ses fiches.
        let known: Option<String> = self
            .db
            .query_row(
                "SELECT publisher_name FROM fiches WHERE publisher = ?1 LIMIT 1",
                [publisher],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let name: String = known
            .unwrap_or_else(|| name.to_owned())
            .chars()
            .take(80)
            .collect();
        self.db
            .execute(
                "INSERT OR REPLACE INTO masked_publishers (publisher, name, at) VALUES (?1, ?2, ?3)",
                params![publisher, name, now as i64],
            )
            .map_err(|e| e.to_string())?;
        // Ses compléments greffés sur les fiches des autres partent aussi.
        self.db
            .execute(
                "DELETE FROM complements WHERE lower(publisher) = ?1",
                [publisher],
            )
            .map_err(|e| e.to_string())?;
        // Ses avis aussi, et leur poids sur la réputation des autres.
        self.drop_reviews_of(publisher).map_err(|e| e.to_string())?;
        // `lower` : des fiches gardées avant le refus des clés en majuscules.
        let removed = self
            .remove_where("lower(publisher) = ?1", publisher)
            .map_err(|e| e.to_string())?;
        self.refresh_reputation(now).map_err(|e| e.to_string())?;
        Ok(removed)
    }

    /// Ne masque plus `publisher` : ses fiches reviendront avec les relevés.
    pub fn unmask_publisher(&self, publisher: &str) -> rusqlite::Result<bool> {
        Ok(self.db.execute(
            "DELETE FROM masked_publishers WHERE publisher = ?1",
            [publisher],
        )? > 0)
    }

    pub fn is_masked(&self, publisher: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT EXISTS (SELECT 1 FROM masked_publishers WHERE publisher = ?1)",
            [publisher],
            |r| r.get(0),
        )
    }

    /// Partageurs masqués, du plus récent au plus ancien.
    pub fn masked_publishers(&self) -> rusqlite::Result<Vec<Masked>> {
        let mut stmt = self
            .db
            .prepare("SELECT publisher, name, at FROM masked_publishers ORDER BY at DESC")?;
        let rows = stmt.query_map([], |r| {
            let publisher: String = r.get(0)?;
            Ok(Masked {
                publisher_fingerprint: fingerprint_hex(&publisher),
                publisher,
                publisher_name: r.get(1)?,
                at: r.get::<_, i64>(2)?.max(0) as u64,
            })
        })?;
        rows.collect()
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use veldra_core::listing::{Category, Listing, ListingBody, FORMAT_VERSION};
    use veldra_core::Identity;

    use crate::catalogue::{Catalogue, SearchQuery};

    fn listing(id: &Identity, title: &str) -> Listing {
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
            publisher_name: "Spammeur".into(),
            published_at: 1,
        }
        .sign(id)
        .unwrap()
    }

    fn total(c: &Catalogue) -> u32 {
        c.search(&SearchQuery {
            limit: 10,
            ..Default::default()
        })
        .unwrap()
        .total
    }

    #[test]
    fn hidden_sharer_disappears_and_is_no_longer_accepted() {
        let c = Catalogue::in_memory().unwrap();
        let (spam, other) = (Identity::generate(), Identity::generate());
        c.insert(&listing(&spam, "Piège 1"), "pair").unwrap();
        c.insert(&listing(&spam, "Piège 2"), "pair").unwrap();
        c.insert(&listing(&other, "Bon film"), "pair").unwrap();
        assert_eq!(total(&c), 3);

        let key = spam.public_key_hex();
        assert_eq!(c.mask_publisher(&key, "ignoré", 10), Ok(2));
        assert_eq!(total(&c), 1);
        // Plus retransmises : seule la fiche de l'autre partageur part.
        assert_eq!(c.since(0, 10).unwrap().len(), 1);
        // Plus acceptées.
        assert!(c.insert(&listing(&spam, "Piège 3"), "pair").is_err());
        let list = c.masked_publishers().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].publisher, key);
        assert_eq!(list[0].publisher_name, "Spammeur");
        assert!(!list[0].publisher_fingerprint.is_empty());

        // Retour en arrière : ses fiches sont de nouveau acceptées.
        assert!(c.unmask_publisher(&key).unwrap());
        assert!(c.masked_publishers().unwrap().is_empty());
        c.insert(&listing(&spam, "Piège 3"), "pair").unwrap();
        assert_eq!(total(&c), 2);
    }

    #[test]
    fn same_key_in_uppercase_does_not_bypass_the_mask() {
        let c = Catalogue::in_memory().unwrap();
        let spam = Identity::generate();
        c.insert(&listing(&spam, "Piège 1"), "pair").unwrap();
        c.mask_publisher(&spam.public_key_hex(), "", 10).unwrap();
        // Même clé écrite en majuscules : signature valide, mais refusée.
        let mut body = listing(&spam, "Piège 2").body;
        body.publisher = spam.public_key_hex().to_ascii_uppercase();
        let upper = body.sign(&spam).unwrap();
        assert!(upper.verify().is_ok());
        assert!(c.insert(&upper, "pair").is_err());
        assert_eq!(total(&c), 0);
    }

    #[test]
    fn its_supplements_leave_and_are_refused() {
        use veldra_core::complement::{ComplementBody, COMPLEMENT_VERSION};
        let c = Catalogue::in_memory().unwrap();
        let (spam, other) = (Identity::generate(), Identity::generate());
        let target = listing(&other, "Bon film");
        c.insert(&target, "pair").unwrap();
        let complement = |at: u64, upper: bool| {
            let key = spam.public_key_hex();
            ComplementBody {
                version: COMPLEMENT_VERSION,
                listing: target.id(),
                tmdb: 603,
                kind: "movie".into(),
                original_title: "Piège".into(),
                original_language: "en".into(),
                year: None,
                genres: Vec::new(),
                runtime: None,
                overview: "Lien piégé.".into(),
                image_hex: None,
                publisher: if upper { key.to_ascii_uppercase() } else { key },
                published_at: at,
            }
            .sign(&spam)
            .unwrap()
        };
        assert_eq!(c.insert_complement(&complement(1, false)), Ok(true));
        c.mask_publisher(&spam.public_key_hex(), "", 10).unwrap();
        assert!(c.complement_for(&target.id()).unwrap().is_none());
        assert_eq!(c.insert_complement(&complement(2, false)), Ok(false));
        assert_eq!(c.insert_complement(&complement(3, true)), Ok(false));
        // La fiche de l'autre partageur reste.
        assert_eq!(total(&c), 1);
    }

    #[test]
    fn own_listings_are_not_hidden() {
        let c = Catalogue::in_memory().unwrap();
        let me = Identity::generate();
        c.insert(&listing(&me, "Mon partage"), "moi").unwrap();
        assert!(c.mask_publisher(&me.public_key_hex(), "moi", 10).is_err());
        assert!(c.mask_publisher("pas une clé", "x", 10).is_err());
        assert_eq!(total(&c), 1);
    }
}
