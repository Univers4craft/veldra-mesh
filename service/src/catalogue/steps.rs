//! Avancement d'une recherche du catalogue, étape par étape : pendant
//! « Charger plus », l'interface montre ce que le service est en train de
//! faire (voir `Catalogue::search`). L'interface donne un numéro de suivi
//! avec sa recherche, puis lit `GET /v1/catalogue/etape/<numéro>` (file
//! rapide de l'API : répond même quand les lectures longues sont occupées).

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Serialize;

/// Étapes de `Catalogue::search`, dans l'ordre.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Compteurs par catégorie : la première lecture qui écarte les
    /// torrents morts et les doublons.
    Filters = 0,
    /// Compteurs par genre et nombre total de fiches.
    Counters = 1,
    /// Partageurs douteux mis après tous les autres.
    Sharers = 2,
    /// Lecture des fiches de la page.
    Page = 3,
}

/// Nombre d'étapes côté service (l'interface ajoute les affiches).
pub const STEPS: usize = 4;
/// Suivis gardés au plus (une recherche à la fois en pratique).
const MAX_TRACKED: usize = 32;
/// Un suivi fini reste lisible un moment, puis il est oublié.
const KEEP: Duration = Duration::from_secs(60);

struct Tracked {
    step: Step,
    debut: Instant,
    durations_ms: Vec<u64>,
    finished: Option<Instant>,
}

static TRACKED: Mutex<Option<HashMap<String, Tracked>>> = Mutex::new(None);

/// Ménage du catalogue en arrière-plan (voir `Catalogue::tidy_plan`) :
/// copies vérifiées et copies à vérifier. L'interface l'affiche pendant
/// une recherche lente, qui en est souvent la cause.
static CLEANUP_DONE: AtomicUsize = AtomicUsize::new(0);
static MENAGE_TOTAL: AtomicUsize = AtomicUsize::new(0);

/// Début du ménage : `total` copies à vérifier.
pub fn menage_debut(total: usize) {
    CLEANUP_DONE.store(0, Ordering::Relaxed);
    MENAGE_TOTAL.store(total, Ordering::Relaxed);
}

/// `n` copies de plus vérifiées.
pub fn cleanup_progress(n: usize) {
    CLEANUP_DONE.fetch_add(n, Ordering::Relaxed);
}

/// Fin du ménage (fini ou arrêté).
pub fn menage_fin() {
    MENAGE_TOTAL.store(0, Ordering::Relaxed);
}

/// Ménage en cours : (copies vérifiées, copies à vérifier).
pub fn menage() -> Option<(usize, usize)> {
    let total = MENAGE_TOTAL.load(Ordering::Relaxed);
    let done = CLEANUP_DONE.load(Ordering::Relaxed).min(total);
    (total > 0 && done < total).then_some((done, total))
}

/// Ce que l'interface lit.
#[derive(Debug, Serialize, PartialEq)]
pub struct Progress {
    /// Étape en cours (0 à 3), ou 4 quand la recherche est finie.
    #[serde(rename = "etape")]
    pub step: usize,
    /// Durée de chaque étape finie, en millisecondes.
    #[serde(rename = "durees_ms")]
    pub durations_ms: Vec<u64>,
    #[serde(rename = "fini")]
    pub finished: bool,
}

/// Numéro de suivi accepté : court, lettres et chiffres seulement.
pub fn valid(id: &str) -> bool {
    (1..=32).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Suivi d'une recherche : chaque `passe` termine l'étape en cours. Sans
/// numéro (ou numéro invalide), rien n'est noté.
pub struct StepTracker(Option<String>);

impl StepTracker {
    pub fn new(id: Option<&str>) -> Self {
        let id = id.filter(|id| valid(id)).map(str::to_owned);
        if let Some(id) = &id {
            let mut guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
            let map = guard.get_or_insert_with(HashMap::new);
            map.retain(|_, s| s.finished.is_none_or(|at| at.elapsed() < KEEP));
            if map.len() >= MAX_TRACKED {
                // Le plus ancien laisse sa place.
                if let Some(old) = map
                    .iter()
                    .min_by_key(|(_, s)| s.debut)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&old);
                }
            }
            let now = Instant::now();
            map.insert(
                id.clone(),
                Tracked {
                    step: Step::Filters,
                    debut: now,
                    durations_ms: Vec::new(),
                    finished: None,
                },
            );
        }
        Self(id)
    }

    /// L'étape en cours est finie, `suivante` commence.
    pub fn passed(&self, next: Step) {
        self.with(|s| {
            while s.durations_ms.len() < next as usize {
                s.durations_ms.push(ms(s.debut.elapsed()));
                s.debut = Instant::now();
            }
            s.step = next;
        });
    }

    fn with(&self, f: impl FnOnce(&mut Tracked)) {
        let Some(id) = &self.0 else { return };
        let mut guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_mut().and_then(|m| m.get_mut(id)) {
            f(s);
        }
    }
}

impl Drop for StepTracker {
    /// Recherche finie (ou en erreur) : la dernière étape est close.
    fn drop(&mut self) {
        self.with(|s| {
            if s.finished.is_none() {
                s.durations_ms.push(ms(s.debut.elapsed()));
                s.finished = Some(Instant::now());
            }
        });
    }
}

fn ms(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// Avancement d'un suivi, `None` s'il est inconnu (pas encore arrivé, ou oublié).
pub fn lire(id: &str) -> Option<Progress> {
    let guard = TRACKED.lock().unwrap_or_else(|e| e.into_inner());
    let s = guard.as_ref()?.get(id)?;
    let finished = s.finished.is_some();
    Some(Progress {
        step: if finished { STEPS } else { s.step as usize },
        durations_ms: s.durations_ms.clone(),
        finished,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_in_order() {
        let step_tracker = StepTracker::new(Some("essai1"));
        assert_eq!(lire("essai1").unwrap().step, 0);
        step_tracker.passed(Step::Counters);
        step_tracker.passed(Step::Page); // Partageurs sautée (aucun douteux)
        let a = lire("essai1").unwrap();
        assert_eq!(a.step, 3);
        assert_eq!(a.durations_ms.len(), 3);
        assert!(!a.finished);
        drop(step_tracker);
        let a = lire("essai1").unwrap();
        assert!(a.finished);
        assert_eq!(a.step, STEPS);
        assert_eq!(a.durations_ms.len(), STEPS);
    }

    #[test]
    fn without_number_nothing_is_rated() {
        let step_tracker = StepTracker::new(Some("../pas bon"));
        step_tracker.passed(Step::Page);
        assert!(lire("../pas bon").is_none());
        assert!(!valid(""));
        assert!(!valid(&"a".repeat(33)));
        assert!(valid("abc123"));
    }
}
