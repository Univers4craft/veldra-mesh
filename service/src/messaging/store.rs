//! Mailboxes and pending mail, in `messages.sqlite3`.
//!
//! A user's mailbox only contains envelopes sealed for them:
//! the service cannot read them. Pending mail keeps what could not
//! yet be sent (recipient off or unreachable) until it expires.

use std::path::Path;

use rusqlite::{params, Connection};
use serde::Serialize;

/// Beyond that, the oldest messages of a mailbox are deleted.
const MAX_PER_BOX: i64 = 20_000;
const MAX_BOX_BYTES: i64 = 256 * 1024 * 1024;
/// All mailboxes combined: beyond that, the heaviest mailbox loses its oldest
/// messages (the one being flooded does not make others lose theirs).
const MAX_TOTAL_BYTES: i64 = 1024 * 1024 * 1024;
const PAGE: i64 = 500;
const MAX_PAGE_BYTES: usize = 8 * 1024 * 1024;

pub struct Store {
    pub(super) db: Connection,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Sealed {
    pub row: i64,
    pub sealed: String,
    /// Time of arrival in the mailbox (0: arrived before version 0.3.5).
    pub received: i64,
}

/// A letter waiting to be sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Pending {
    pub id: i64,
    pub to_user: Option<String>,
    pub to_node: Option<String>,
    pub letter: String,
    pub tries: u32,
}

impl Store {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let store = Self {
            db: Connection::open(path)?,
        };
        store.db.execute_batch("PRAGMA journal_mode = WAL;")?;
        store.init()?;
        Ok(store)
    }

    #[cfg(test)]
    pub fn in_memory() -> rusqlite::Result<Self> {
        let store = Self {
            db: Connection::open_in_memory()?,
        };
        store.init()?;
        Ok(store)
    }

    fn init(&self) -> rusqlite::Result<()> {
        self.db.execute_batch(
            "CREATE TABLE IF NOT EXISTS boite (
                row INTEGER PRIMARY KEY,
                owner TEXT NOT NULL,
                sealed BLOB NOT NULL,
                hash TEXT NOT NULL UNIQUE
            );
            CREATE INDEX IF NOT EXISTS boite_owner ON boite (owner, row);
            CREATE TABLE IF NOT EXISTS envoi (
                id INTEGER PRIMARY KEY,
                to_user TEXT,
                to_node TEXT,
                letter TEXT NOT NULL,
                expires INTEGER NOT NULL,
                next_try INTEGER NOT NULL DEFAULT 0,
                tries INTEGER NOT NULL DEFAULT 0
            );",
        )?;
        // Arrival time, to refuse messages from a blocked person
        // received after the block (column added in 0.3.5).
        let has_received: bool = self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM pragma_table_info('boite') WHERE name = 'received')",
            [],
            |r| r.get(0),
        )?;
        if !has_received {
            self.db.execute_batch(
                "ALTER TABLE boite ADD COLUMN received INTEGER NOT NULL DEFAULT 0;",
            )?;
        }
        super::listings::init(&self.db)
    }

    /// Stores an envelope; an envelope already received is not duplicated.
    pub fn deposit(&self, owner: &str, sealed: &[u8]) -> rusqlite::Result<bool> {
        let hash = sha1_smol::Sha1::from(sealed).digest().to_string();
        let added = self.db.execute(
            "INSERT OR IGNORE INTO boite (owner, sealed, hash, received) VALUES (?1, ?2, ?3, ?4)",
            params![owner, sealed, hash, super::now() as i64],
        )? > 0;
        if added {
            self.db.execute(
                "DELETE FROM boite WHERE owner = ?1 AND row <= (
                    SELECT row FROM boite WHERE owner = ?1 ORDER BY row DESC LIMIT 1 OFFSET ?2)",
                params![owner, MAX_PER_BOX],
            )?;
            self.trim(Some(owner), MAX_BOX_BYTES)?;
            self.trim(None, MAX_TOTAL_BYTES)?;
        }
        Ok(added)
    }

    /// Is this message already in the mailbox of `owner`?
    pub fn holds(&self, owner: &str, sealed: &[u8]) -> rusqlite::Result<bool> {
        let hash = sha1_smol::Sha1::from(sealed).digest().to_string();
        self.db.query_row(
            "SELECT EXISTS(SELECT 1 FROM boite WHERE owner = ?1 AND hash = ?2)",
            params![owner, hash],
            |r| r.get(0),
        )
    }

    /// Brings a mailbox (`owner`) or the whole (`None`) back under `max` bytes,
    /// by deleting the oldest messages of the heaviest mailbox.
    fn trim(&self, owner: Option<&str>, max: i64) -> rusqlite::Result<()> {
        let total: i64 = self.db.query_row(
            "SELECT COALESCE(SUM(length(sealed)), 0) FROM boite WHERE ?1 IS NULL OR owner = ?1",
            [owner],
            |r| r.get(0),
        )?;
        let mut excess = total - max;
        while excess > 0 {
            let victim: Option<(i64, i64)> = self
                .db
                .query_row(
                    "SELECT row, length(sealed) FROM boite WHERE owner = COALESCE(?1, (
                         SELECT owner FROM boite GROUP BY owner
                         ORDER BY SUM(length(sealed)) DESC LIMIT 1))
                     ORDER BY row LIMIT 1",
                    [owner],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .ok();
            let Some((row, size)) = victim else { break };
            self.db.execute("DELETE FROM boite WHERE row = ?1", [row])?;
            excess -= size.max(1);
        }
        Ok(())
    }

    pub fn mailbox(&self, owner: &str, after: i64) -> rusqlite::Result<Vec<Sealed>> {
        let mut stmt = self.db.prepare(
            "SELECT row, sealed, received FROM boite WHERE owner = ?1 AND row > ?2 ORDER BY row LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![owner, after, PAGE], |r| {
            Ok(Sealed {
                row: r.get(0)?,
                sealed: hex::encode(r.get::<_, Vec<u8>>(1)?),
                received: r.get(2)?,
            })
        })?;
        // Attachments: a page stays under 8 MB, the rest comes after.
        let mut total = 0usize;
        let mut page = Vec::new();
        for row in rows {
            let row = row?;
            total += row.sealed.len();
            if total > MAX_PAGE_BYTES && !page.is_empty() {
                break;
            }
            page.push(row);
        }
        Ok(page)
    }

    /// Deletes messages from the mailbox of `owner` (conversation deleted,
    /// or messages from a blocked person). Returns the number deleted.
    pub fn forget(&self, owner: &str, rows: &[i64]) -> rusqlite::Result<usize> {
        let mut stmt = self
            .db
            .prepare("DELETE FROM boite WHERE owner = ?1 AND row = ?2")?;
        let mut gone = 0;
        for row in rows {
            gone += stmt.execute(params![owner, row])?;
        }
        Ok(gone)
    }

    pub fn enqueue(
        &self,
        to_user: Option<&str>,
        to_node: Option<&str>,
        letter: &str,
        expires: u64,
    ) -> rusqlite::Result<()> {
        self.db.execute(
            "INSERT INTO envoi (to_user, to_node, letter, expires) VALUES (?1, ?2, ?3, ?4)",
            params![to_user, to_node, letter, expires as i64],
        )?;
        Ok(())
    }

    /// Letters to try now; expired ones are abandoned.
    pub fn due(&self, now: u64) -> rusqlite::Result<Vec<Pending>> {
        self.db
            .execute("DELETE FROM envoi WHERE expires <= ?1", [now as i64])?;
        let mut stmt = self.db.prepare(
            "SELECT id, to_user, to_node, letter, tries FROM envoi WHERE next_try <= ?1 ORDER BY id LIMIT 200",
        )?;
        let rows = stmt.query_map([now as i64], pending)?;
        rows.collect()
    }

    /// All the pending mail (for a service that comes to fetch it).
    pub fn all_pending(&self, now: u64) -> rusqlite::Result<Vec<Pending>> {
        let mut stmt = self.db.prepare(
            "SELECT id, to_user, to_node, letter, tries FROM envoi WHERE expires > ?1 ORDER BY id LIMIT 1000",
        )?;
        let rows = stmt.query_map([now as i64], pending)?;
        rows.collect()
    }

    pub fn delivered(&self, id: i64) -> rusqlite::Result<()> {
        self.db.execute("DELETE FROM envoi WHERE id = ?1", [id])?;
        Ok(())
    }

    /// Failure: we retry later and later, one hour at most.
    pub fn retry_later(&self, id: i64, tries: u32, now: u64) -> rusqlite::Result<()> {
        let wait = (30u64 << tries.min(7)).min(3600);
        self.db.execute(
            "UPDATE envoi SET tries = tries + 1, next_try = ?2 WHERE id = ?1",
            params![id, (now + wait) as i64],
        )?;
        Ok(())
    }

    /// Replaces a pending letter (proof of work added).
    pub fn set_letter(&self, id: i64, letter: &str) -> rusqlite::Result<()> {
        self.db.execute(
            "UPDATE envoi SET letter = ?2 WHERE id = ?1",
            params![id, letter],
        )?;
        Ok(())
    }

    /// Letter picked up by its recipient: it leaves within an hour, the
    /// time for it to confirm by taking it again if the first time got lost.
    pub fn picked_up(&self, id: i64, now: u64) -> rusqlite::Result<()> {
        self.db.execute(
            "UPDATE envoi SET expires = MIN(expires, ?2) WHERE id = ?1",
            params![id, (now + 3600) as i64],
        )?;
        Ok(())
    }
}

fn pending(r: &rusqlite::Row<'_>) -> rusqlite::Result<Pending> {
    Ok(Pending {
        id: r.get(0)?,
        to_user: r.get(1)?,
        to_node: r.get(2)?,
        letter: r.get(3)?,
        tries: r.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrival_time_and_erasure() {
        let store = Store::in_memory().unwrap();
        store.deposit("moi", b"un").unwrap();
        store.deposit("moi", b"deux").unwrap();
        store.deposit("autre", b"trois").unwrap();
        let box_ = store.mailbox("moi", 0).unwrap();
        assert_eq!(box_.len(), 2);
        assert!(box_.iter().all(|s| s.received > 0));
        // Only the rows of its own mailbox are deleted.
        let other = store.mailbox("autre", 0).unwrap()[0].row;
        assert_eq!(store.forget("moi", &[box_[0].row, other]).unwrap(), 1);
        assert_eq!(store.mailbox("moi", 0).unwrap().len(), 1);
        assert_eq!(store.mailbox("autre", 0).unwrap().len(), 1);
    }

    #[test]
    fn old_mailbox_without_arrival_time() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.db");
        {
            let db = Connection::open(&path).unwrap();
            db.execute_batch(
                "CREATE TABLE boite (row INTEGER PRIMARY KEY, owner TEXT NOT NULL,
                    sealed BLOB NOT NULL, hash TEXT NOT NULL UNIQUE);
                 INSERT INTO boite (owner, sealed, hash) VALUES ('moi', x'00', 'h');",
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(store.mailbox("moi", 0).unwrap()[0].received, 0);
        store.deposit("moi", b"neuf").unwrap();
        assert!(store.mailbox("moi", 0).unwrap()[1].received > 0);
    }

    #[test]
    fn mailbox_without_duplicate() {
        let s = Store::in_memory().unwrap();
        assert!(s.deposit("alice", b"abc").unwrap());
        assert!(!s.deposit("alice", b"abc").unwrap());
        s.deposit("bob", b"xyz").unwrap();
        let a = s.mailbox("alice", 0).unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].sealed, hex::encode(b"abc"));
        assert!(s.mailbox("alice", a[0].row).unwrap().is_empty());
    }

    #[test]
    fn heaviest_mailbox_emptied_first() {
        let s = Store::in_memory().unwrap();
        for n in 0..10u8 {
            s.deposit("alice", &[n; 100]).unwrap();
        }
        s.deposit("bob", &[201; 100]).unwrap();
        s.deposit("bob", &[202; 100]).unwrap();
        // Cap of 700 bytes: only alice's mailbox loses its oldest.
        s.trim(None, 700).unwrap();
        let alice = s.mailbox("alice", 0).unwrap();
        assert_eq!(alice.len(), 5);
        assert_eq!(alice[0].sealed, hex::encode([5u8; 100]));
        assert_eq!(s.mailbox("bob", 0).unwrap().len(), 2);
        // Cap of one mailbox.
        s.trim(Some("bob"), 150).unwrap();
        assert_eq!(s.mailbox("bob", 0).unwrap().len(), 1);
    }

    #[test]
    fn wait_expiry_and_retry() {
        let s = Store::in_memory().unwrap();
        s.enqueue(Some("bob"), None, "{}", 100).unwrap();
        s.enqueue(None, Some("node"), "{}", 10).unwrap();
        let due = s.due(50).unwrap();
        assert_eq!(due.len(), 1);
        s.retry_later(due[0].id, 0, 50).unwrap();
        assert!(s.due(60).unwrap().is_empty());
        assert_eq!(s.due(81).unwrap().len(), 1);
        s.delivered(due[0].id).unwrap();
        assert!(s.all_pending(0).unwrap().is_empty());
    }
}
