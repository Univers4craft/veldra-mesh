//! Read connections of the interface: search, listings,
//! images and counters go through them, never behind the import or
//! the info sources that hold the write connection.
//!
//! Two separate pools: short reads (opening a listing, an
//! image) never queue behind long reads (catalogue list
//! and its counters, background tasks). A long read is also
//! cut after `HEAVY_LIMIT`: it never holds a
//! connection indefinitely.

use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::Catalogue;

/// Short reads served at the same time.
const QUICK: usize = 4;
/// Thumbnails served at the same time: a grid asks for dozens
/// at once, they must not delay the opening of a listing.
const IMAGES: usize = 4;
/// Long reads served at the same time.
const HEAVY: usize = 3;
/// Beyond this, a long read is interrupted ("interrupted" error).
pub const HEAVY_LIMIT: Duration = Duration::from_secs(20);
/// Number of SQLite steps between two looks at the clock.
const CHECK_EVERY: i32 = 10_000;

struct Slot {
    db: Mutex<Catalogue>,
    /// Deadline in milliseconds since `epoch` (0: none).
    deadline: Arc<AtomicU64>,
}

struct Pool {
    slots: Vec<Slot>,
    next: AtomicUsize,
}

impl Pool {
    fn open(path: &Path, count: usize, epoch: Instant) -> rusqlite::Result<Self> {
        let slots = (0..count)
            .map(|_| {
                let mut cat = Catalogue::open_reader(path)?;
                let deadline = Arc::new(AtomicU64::new(0));
                let watched = deadline.clone();
                cat.db.progress_handler(
                    CHECK_EVERY,
                    Some(move || {
                        let at = watched.load(Ordering::Relaxed);
                        at != 0 && epoch.elapsed().as_millis() as u64 > at
                    }),
                )?;
                Ok(Slot {
                    db: Mutex::new(cat),
                    deadline,
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Self {
            slots,
            next: AtomicUsize::new(0),
        })
    }

    /// A free connection, or failing that the next one in order.
    fn take(&self) -> (MutexGuard<'_, Catalogue>, &Slot) {
        for slot in &self.slots {
            if let Ok(guard) = slot.db.try_lock() {
                return (guard, slot);
            }
        }
        let i = self.next.fetch_add(1, Ordering::Relaxed) % self.slots.len();
        let slot = &self.slots[i];
        (slot.db.lock().unwrap_or_else(|e| e.into_inner()), slot)
    }
}

#[derive(Clone)]
pub struct Readers {
    quick: Arc<Pool>,
    images: Arc<Pool>,
    heavy: Arc<Pool>,
    epoch: Instant,
}

impl Readers {
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let epoch = Instant::now();
        Ok(Self {
            quick: Arc::new(Pool::open(path, QUICK, epoch)?),
            images: Arc::new(Pool::open(path, IMAGES, epoch)?),
            heavy: Arc::new(Pool::open(path, HEAVY, epoch)?),
            epoch,
        })
    }

    /// Short read (a listing, an image, a few rows).
    pub fn get(&self) -> Reader<'_> {
        let (guard, _) = self.quick.take();
        Reader {
            guard,
            deadline: None,
        }
    }

    /// Read of a thumbnail, on its own connections.
    pub fn images(&self) -> Reader<'_> {
        let (guard, _) = self.images.take();
        Reader {
            guard,
            deadline: None,
        }
    }

    /// Long read (catalogue list, counters, background tasks):
    /// on its own connections, cut after `HEAVY_LIMIT`.
    pub fn heavy(&self) -> Reader<'_> {
        let (guard, slot) = self.heavy.take();
        let at = self.epoch.elapsed() + HEAVY_LIMIT;
        slot.deadline
            .store(at.as_millis().max(1) as u64, Ordering::Relaxed);
        Reader {
            guard,
            deadline: Some(&slot.deadline),
        }
    }
}

/// Borrowed connection: returned (and its deadline cleared) at the end.
pub struct Reader<'a> {
    guard: MutexGuard<'a, Catalogue>,
    deadline: Option<&'a AtomicU64>,
}

impl Deref for Reader<'_> {
    type Target = Catalogue;
    fn deref(&self) -> &Catalogue {
        &self.guard
    }
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if let Some(d) = self.deadline {
            d.store(0, Ordering::Relaxed);
        }
    }
}

/// Read cut for lack of time (see `HEAVY_LIMIT`).
pub fn is_interrupted(e: &rusqlite::Error) -> bool {
    matches!(
        e,
        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::OperationInterrupted
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_during_a_write() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        let writer = Catalogue::open(&path).unwrap();
        let readers = Readers::open(&path).unwrap();
        writer.db.execute_batch("BEGIN IMMEDIATE;").unwrap();
        let found = readers.get().search(&Default::default()).unwrap();
        assert_eq!(found.total, 0);
        let found = readers.heavy().search(&Default::default()).unwrap();
        assert_eq!(found.total, 0);
        writer.db.execute_batch("COMMIT;").unwrap();
    }

    #[test]
    fn long_reads_do_not_take_the_short_connections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        let readers = Readers::open(&path).unwrap();
        let held: Vec<_> = (0..HEAVY).map(|_| readers.heavy()).collect();
        // All the long connections are taken: a short read
        // goes through anyway, without waiting.
        let (tx, rx) = std::sync::mpsc::channel();
        let r = readers.clone();
        std::thread::spawn(move || {
            let n = r.get().search(&Default::default()).unwrap().total;
            tx.send(n).unwrap();
        });
        assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), 0);
        drop(held);
    }

    #[test]
    fn overlong_long_read_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        let readers = Readers::open(&path).unwrap();
        let cat = readers.heavy();
        // Deadline already passed: the next query is cut.
        let slot = readers
            .heavy
            .slots
            .iter()
            .find(|s| s.db.try_lock().is_err());
        slot.unwrap().deadline.store(1, Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(5));
        let err = cat
            .db
            .query_row(
                "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 100000000)
                 SELECT count(*) FROM n",
                [],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_err();
        assert!(is_interrupted(&err), "{err}");
        drop(cat);
        // Once returned, the connection starts again without a deadline.
        let ok: i64 = readers
            .get()
            .db
            .query_row("SELECT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, 1);
    }
}
