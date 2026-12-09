//! Calendrier : les événements de l'utilisateur (gardés sur ce PC, dans
//! `calendrier.json`) et les sorties à venir, demandées aux sources d'infos
//! seulement quand le calendrier les affiche.
//!
//! L'API locale répond une requête à la fois : les sorties sont donc
//! cherchées en tâche de fond et gardées en mémoire. Une première réponse dit
//! « en cours » ; le calendrier redemande quelques secondes plus tard.

mod dates;
pub mod local;
mod sources;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

pub use dates::Month;

/// Sorties gardées en mémoire avant d'être redemandées.
const FRESH_FOR: Duration = Duration::from_secs(6 * 3600);
/// Après une erreur, nouvel essai possible au bout de ce délai.
const RETRY_AFTER: Duration = Duration::from_secs(10 * 60);
const MAX_EVENTS: usize = 5000;
const MAX_TITLE: usize = 120;
const MAX_NOTE: usize = 1000;

pub const SOURCES: [&str; 4] = ["tmdb", "tvmaze", "igdb", "musicbrainz"];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    #[serde(default)]
    pub id: String,
    /// « AAAA-MM-JJ ».
    pub date: String,
    /// « HH:MM », ou vide pour toute la journée.
    #[serde(default)]
    pub time: String,
    pub title: String,
    #[serde(default)]
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReleaseItem {
    pub source: &'static str,
    /// « film », « serie », « jeu » ou « musique ».
    pub kind: &'static str,
    pub date: String,
    pub title: String,
    /// Plateformes, épisode ou artiste.
    pub detail: String,
}

#[derive(Clone)]
enum Fetch {
    Loading,
    Ready(Vec<ReleaseItem>),
    Failed(String),
}

/// Ce qu'on demande à une source : le mois, le pays et la langue.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Want {
    pub source: &'static str,
    pub month: Month,
    pub country: String,
    pub language: String,
}

#[derive(Serialize)]
pub struct MonthView {
    pub events: Vec<Event>,
    pub releases: Vec<ReleaseItem>,
    /// Sources encore en train de chercher.
    pub loading: Vec<&'static str>,
    pub errors: HashMap<&'static str, String>,
}

pub struct Calendar {
    file: PathBuf,
    events: Mutex<Vec<Event>>,
    cache: Mutex<HashMap<Want, (Fetch, Instant)>>,
}

impl Calendar {
    pub fn new() -> Arc<Self> {
        Self::in_file(veldra_core::paths::data_dir().join("calendrier.json"))
    }

    pub fn in_file(file: PathBuf) -> Arc<Self> {
        let events = std::fs::read(&file)
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<Event>>(&b).ok())
            .unwrap_or_default();
        Arc::new(Self {
            file,
            events: Mutex::new(events),
            cache: Mutex::new(HashMap::new()),
        })
    }

    /// Événements et sorties d'un mois ; lance les recherches manquantes.
    pub fn month(
        self: &Arc<Self>,
        rt: &tokio::runtime::Handle,
        month: Month,
        sources: &[&'static str],
        country: &str,
        language: &str,
    ) -> MonthView {
        let prefix = month.prefix();
        let events = self
            .events
            .lock()
            .map(|e| {
                e.iter()
                    .filter(|e| e.date.starts_with(&prefix))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let mut view = MonthView {
            events,
            releases: Vec::new(),
            loading: Vec::new(),
            errors: HashMap::new(),
        };
        let Ok(mut cache) = self.cache.lock() else {
            return view;
        };
        for &source in sources {
            let want = Want {
                source,
                month,
                country: country.to_owned(),
                language: language.to_owned(),
            };
            let stale = match cache.get(&want) {
                None => true,
                Some((Fetch::Loading, _)) => false,
                Some((Fetch::Ready(_), at)) => at.elapsed() > FRESH_FOR,
                Some((Fetch::Failed(_), at)) => at.elapsed() > RETRY_AFTER,
            };
            if stale {
                cache.insert(want.clone(), (Fetch::Loading, Instant::now()));
                let me = Arc::clone(self);
                let want = want.clone();
                rt.spawn(async move {
                    let result = match sources::fetch(&want).await {
                        Ok(items) => Fetch::Ready(items),
                        Err(e) => Fetch::Failed(e.to_string()),
                    };
                    if let Ok(mut cache) = me.cache.lock() {
                        cache.insert(want, (result, Instant::now()));
                    }
                });
            }
            match cache.get(&want) {
                Some((Fetch::Ready(items), _)) => view.releases.extend(items.iter().cloned()),
                Some((Fetch::Failed(e), _)) => {
                    view.errors.insert(source, e.clone());
                }
                _ => view.loading.push(source),
            }
        }
        view.releases.sort_by(|a, b| a.date.cmp(&b.date));
        view
    }

    pub fn add(&self, mut event: Event) -> Result<Event, String> {
        event.title = event.title.trim().chars().take(MAX_TITLE).collect();
        event.note = event.note.trim().chars().take(MAX_NOTE).collect();
        if event.title.is_empty() {
            return Err("Donnez un titre à l'événement.".into());
        }
        if !dates::is_date(&event.date) || !(event.time.is_empty() || dates::is_time(&event.time)) {
            return Err("Date ou heure invalide.".into());
        }
        let mut events = self.events.lock().map_err(|_| "calendrier indisponible")?;
        if event.id.is_empty() {
            if events.len() >= MAX_EVENTS {
                return Err("Trop d'événements.".into());
            }
            event.id = new_id();
            events.push(event.clone());
        } else {
            let slot = events
                .iter_mut()
                .find(|e| e.id == event.id)
                .ok_or("Événement introuvable.")?;
            *slot = event.clone();
        }
        self.save(&events)?;
        Ok(event)
    }

    pub fn remove(&self, id: &str) -> Result<(), String> {
        let mut events = self.events.lock().map_err(|_| "calendrier indisponible")?;
        events.retain(|e| e.id != id);
        self.save(&events)
    }

    fn save(&self, events: &[Event]) -> Result<(), String> {
        let bytes = serde_json::to_vec(events).map_err(|e| e.to_string())?;
        veldra_core::fsutil::write_private(&self.file, &bytes)
            .map_err(|_| "Impossible d'enregistrer le calendrier.".to_owned())
    }
}

fn new_id() -> String {
    use std::sync::atomic::{AtomicU32, Ordering};
    static COUNTER: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!("{nanos:x}{:x}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(date: &str, title: &str) -> Event {
        Event {
            id: String::new(),
            date: date.into(),
            time: String::new(),
            title: title.into(),
            note: String::new(),
        }
    }

    #[test]
    fn events_kept_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("calendrier.json");
        let cal = Calendar::in_file(file.clone());
        let added = cal.add(event("2026-12-24", "Réveillon")).unwrap();
        assert!(!added.id.is_empty());
        assert!(cal.add(event("2026-13-01", "Mauvaise date")).is_err());
        assert!(cal.add(event("2026-12-01", "  ")).is_err());

        let again = Calendar::in_file(file);
        let rt = tokio::runtime::Runtime::new().unwrap();
        let view = again.month(
            rt.handle(),
            Month::parse("2026-12").unwrap(),
            &[],
            "FR",
            "fr-FR",
        );
        assert_eq!(view.events.len(), 1);
        again.remove(&added.id).unwrap();
        let view = again.month(
            rt.handle(),
            Month::parse("2026-12").unwrap(),
            &[],
            "FR",
            "fr-FR",
        );
        assert!(view.events.is_empty());
    }
}
