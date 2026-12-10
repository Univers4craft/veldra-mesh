//! What the followed Channels read from the catalogue: listings of a sharer
//! key, latest arrival and news since a date.

use rusqlite::OptionalExtension;
use serde::Serialize;

use super::Catalogue;

/// Summary of a sharer in this PC's catalogue.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct PublisherSummary {
    #[serde(rename = "fiches")]
    pub listings: u32,
    /// Arrival on this PC of their latest listing (seconds).
    pub last_added: Option<u64>,
    /// Nickname from their most recent listing.
    pub name: Option<String>,
}

/// Listings that arrived since a date.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Arrived {
    pub count: u32,
    /// The most recent one: identifier and title.
    pub latest: Option<(String, String)>,
}

impl Catalogue {
    pub fn publisher_summary(&self, publisher: &str) -> rusqlite::Result<PublisherSummary> {
        let (listings, last): (u32, Option<i64>) = self.db.query_row(
            "SELECT COUNT(*), MAX(added_at) FROM fiches WHERE publisher = ?1",
            [publisher],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        let name = self
            .db
            .query_row(
                "SELECT publisher_name FROM fiches WHERE publisher = ?1
                 ORDER BY added_at DESC LIMIT 1",
                [publisher],
                |r| r.get(0),
            )
            .optional()?;
        Ok(PublisherSummary {
            listings,
            last_added: last.map(|t| t.max(0) as u64),
            name,
        })
    }

    /// Listings of `publisher` that arrived on this PC after `since`.
    pub fn publisher_arrived_since(
        &self,
        publisher: &str,
        since: u64,
    ) -> rusqlite::Result<Arrived> {
        let count: u32 = self.db.query_row(
            "SELECT COUNT(*) FROM fiches WHERE publisher = ?1 AND added_at > ?2",
            rusqlite::params![publisher, since as i64],
            |r| r.get(0),
        )?;
        if count == 0 {
            return Ok(Arrived::default());
        }
        let latest = self
            .db
            .query_row(
                "SELECT id, title FROM fiches WHERE publisher = ?1 AND added_at > ?2
                 ORDER BY added_at DESC LIMIT 1",
                rusqlite::params![publisher, since as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        Ok(Arrived { count, latest })
    }

    /// Minimal listing, for the tests of other modules.
    #[cfg(test)]
    pub fn insert_bare_for_test(
        &self,
        id: &str,
        title: &str,
        publisher: &str,
        name: &str,
        added_at: i64,
    ) {
        self.db
            .execute(
                "INSERT INTO fiches (id, category, title, size_bytes, publisher, publisher_name,
                 published_at, has_image, json, origin, added_at)
                 VALUES (?1, 'film', ?2, 1, ?3, ?4, 0, 0, '{}', 'pair', ?5)",
                rusqlite::params![id, title, publisher, name, added_at],
            )
            .unwrap();
    }
}
