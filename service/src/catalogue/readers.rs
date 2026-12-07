//! Connexions de lecture de l'interface : la recherche, les fiches, les
//! images et les compteurs passent par elles, jamais derrière l'import ou
//! les sources d'infos qui tiennent la connexion d'écriture.
//!
//! Deux réserves séparées : les lectures courtes (ouvrir une fiche, une
//! image) ne font jamais la queue derrière les lectures longues (liste du
//! catalogue et ses compteurs, tâches de fond). Une lecture longue est en
//! plus coupée au bout de `HEAVY_LIMIT` : elle ne tient jamais une
//! connexion indéfiniment.

use std::ops::Deref;
use std::path::Path;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::Catalogue;

/// Lectures courtes servies en même temps.
const QUICK: usize = 4;
/// Vignettes servies en même temps : une grille en demande des dizaines
/// d'un coup, elles ne doivent pas retarder l'ouverture d'une fiche.
const IMAGES: usize = 4;
/// Lectures longues servies en même temps.
const HEAVY: usize = 3;
/// Au-delà, une lecture longue est interrompue (erreur « interrupted »).
pub const HEAVY_LIMIT: Duration = Duration::from_secs(20);
/// Nombre d'étapes SQLite entre deux regards sur l'heure.
const CHECK_EVERY: i32 = 10_000;

struct Slot {
    db: Mutex<Catalogue>,
    /// Échéance en millisecondes depuis `epoch` (0 : aucune).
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
                let cat = Catalogue::open_reader(path)?;
                let deadline = Arc::new(AtomicU64::new(0));
                let watched = deadline.clone();
                cat.db.progress_handler(
                    CHECK_EVERY,
                    Some(move || {
                        let at = watched.load(Ordering::Relaxed);
                        at != 0 && epoch.elapsed().as_millis() as u64 > at
                    }),
                );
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

    /// Une connexion libre, ou à défaut la suivante dans l'ordre.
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

    /// Lecture courte (une fiche, une image, quelques lignes).
    pub fn get(&self) -> Reader<'_> {
        let (guard, _) = self.quick.take();
        Reader {
            guard,
            deadline: None,
        }
    }

    /// Lecture d'une vignette, sur ses propres connexions.
    pub fn images(&self) -> Reader<'_> {
        let (guard, _) = self.images.take();
        Reader {
            guard,
            deadline: None,
        }
    }

    /// Lecture longue (liste du catalogue, compteurs, tâches de fond) :
    /// sur ses propres connexions, coupée au bout de `HEAVY_LIMIT`.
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

/// Connexion empruntée : rendue (et son échéance effacée) à la fin.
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

/// Lecture coupée faute de temps (voir `HEAVY_LIMIT`).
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
    fn lit_pendant_une_ecriture() {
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
    fn les_lectures_longues_ne_prennent_pas_les_connexions_courtes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        let readers = Readers::open(&path).unwrap();
        let held: Vec<_> = (0..HEAVY).map(|_| readers.heavy()).collect();
        // Toutes les connexions longues sont prises : une lecture courte
        // passe quand même, sans attendre.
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
    fn une_lecture_longue_trop_longue_est_coupee() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("c.sqlite3");
        drop(Catalogue::open(&path).unwrap());
        let readers = Readers::open(&path).unwrap();
        let cat = readers.heavy();
        // Échéance déjà passée : la requête suivante est coupée.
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
        // Rendue, la connexion repart sans échéance.
        let ok: i64 = readers
            .get()
            .db
            .query_row("SELECT 1", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ok, 1);
    }
}
