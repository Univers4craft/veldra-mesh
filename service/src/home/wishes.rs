//! Demandes (Catalogue › Demandes) : les films et séries que les
//! utilisateurs aimeraient trouver. Chaque demande est signée par son
//! auteur et passe de Veldra en Veldra : chaque service sert les siennes et
//! celles qu'il a reçues (`/v1/demandes` du serveur public), et relève
//! celles des pairs avec leurs fiches.
//!
//! Dès qu'une fiche de l'œuvre demandée arrive au catalogue, le demandeur
//! est prévenu par son propre logiciel (voir `Wishes::fulfilled`).

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::wish::{Wish, WishBody};
use veldra_core::Identity;

use crate::catalogue::Catalogue;
use crate::import::text::now;

/// Une demande s'éteint au bout de 60 jours.
const LIFETIME: u64 = 60 * 86_400;
/// Demandes reçues gardées, en tout et par personne.
const TOTAL: usize = 3000;
const PER_REQUESTER: usize = 30;
/// Demandes en cours par utilisateur de ce PC.
pub const MAX_MINE: usize = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Mine {
    wish: Wish,
    /// Vrai une fois l'utilisateur prévenu que l'œuvre est arrivée.
    #[serde(default)]
    notified: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct State {
    #[serde(default)]
    mine: Vec<Mine>,
    #[serde(default)]
    received: Vec<Wish>,
}

/// Une ligne du tableau des demandes, regroupée par œuvre.
#[derive(Debug, Serialize, PartialEq)]
pub struct Entry {
    pub work: String,
    pub kind: String,
    pub tmdb: u64,
    pub title: String,
    pub year: Option<u16>,
    pub poster_hex: Option<String>,
    /// Pseudos des demandeurs (le nombre fait le classement).
    pub by: Vec<String>,
    pub mine: bool,
    pub requested_at: u64,
    /// Fiche du catalogue de cette œuvre, si elle existe déjà.
    pub available: Option<String>,
}

pub struct Wishes {
    key: Identity,
    state: Mutex<State>,
    file: Option<PathBuf>,
}

impl Wishes {
    pub fn open(key: Identity, file: PathBuf) -> Self {
        let state = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            key,
            state: Mutex::new(state),
            file: Some(file),
        }
    }

    #[cfg(test)]
    pub fn in_memory(key: Identity) -> Self {
        Self {
            key,
            state: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, state: &State) {
        if let (Some(file), Ok(json)) = (&self.file, serde_json::to_vec(state)) {
            super::write_file(file, &json);
        }
    }

    pub fn add(
        &self,
        kind: &str,
        tmdb: u64,
        title: &str,
        year: Option<u16>,
        poster: Option<Vec<u8>>,
        pseudo: &str,
    ) -> Result<(), String> {
        let wish = WishBody {
            kind: kind.to_owned(),
            tmdb,
            title: title.trim().to_owned(),
            year,
            poster_hex: poster
                .filter(|p| p.len() <= veldra_core::wish::MAX_POSTER_BYTES)
                .map(hex::encode),
            requester: self.key.public_key_hex(),
            requester_name: if pseudo.trim().is_empty() {
                "Anonyme".into()
            } else {
                pseudo
                    .trim()
                    .chars()
                    .take(veldra_core::wish::MAX_NAME)
                    .collect()
            },
            requested_at: now(),
        }
        .sign(&self.key)
        .map_err(str::to_owned)?;
        let mut state = self.lock();
        if state
            .mine
            .iter()
            .any(|m| m.wish.body.work() == wish.body.work())
        {
            return Ok(());
        }
        state.mine.retain(|m| !expired(&m.wish));
        if state.mine.len() >= MAX_MINE {
            return Err("Vous avez déjà 30 demandes en cours.".into());
        }
        state.mine.push(Mine {
            wish,
            notified: false,
        });
        self.save(&state);
        Ok(())
    }

    pub fn withdraw(&self, work: &str) {
        let mut state = self.lock();
        state.mine.retain(|m| m.wish.body.work() != work);
        self.save(&state);
    }

    /// Ce que ce PC sert aux autres : ses demandes en attente et celles reçues.
    pub fn public(&self) -> Vec<Wish> {
        let state = self.lock();
        state
            .mine
            .iter()
            .filter(|m| !m.notified)
            .map(|m| &m.wish)
            .chain(state.received.iter())
            .filter(|w| !expired(w))
            .cloned()
            .collect()
    }

    /// Demandes relevées chez un pair (vérifiées une à une).
    pub fn receive(&self, list: Vec<Wish>) {
        let me = self.key.public_key_hex();
        let mut state = self.lock();
        let mut changed = false;
        for wish in list.into_iter().take(TOTAL) {
            if wish.body.requester == me || expired(&wish) || !wish.verify() {
                continue;
            }
            let same = |w: &Wish| {
                w.body.requester == wish.body.requester && w.body.work() == wish.body.work()
            };
            if let Some(old) = state.received.iter_mut().find(|w| same(w)) {
                if old.body.requested_at < wish.body.requested_at {
                    *old = wish;
                    changed = true;
                }
                continue;
            }
            let count = state
                .received
                .iter()
                .filter(|w| w.body.requester == wish.body.requester)
                .count();
            if count < PER_REQUESTER {
                state.received.push(wish);
                changed = true;
            }
        }
        if changed {
            state.received.retain(|w| !expired(w));
            let excess = state.received.len().saturating_sub(TOTAL);
            state.received.drain(..excess);
            self.save(&state);
        }
    }

    /// Le tableau : une ligne par œuvre, les plus demandées d'abord, les
    /// œuvres déjà disponibles en dernier.
    pub fn board(&self, cat: &Catalogue) -> Vec<Entry> {
        let state = self.lock();
        let mut by_work: BTreeMap<String, Entry> = BTreeMap::new();
        let mine = state.mine.iter().map(|m| (&m.wish, true));
        let others = state.received.iter().map(|w| (w, false));
        for (wish, is_mine) in mine.chain(others) {
            if expired(wish) {
                continue;
            }
            let b = &wish.body;
            let entry = by_work.entry(b.work()).or_insert_with(|| Entry {
                work: b.work(),
                kind: b.kind.clone(),
                tmdb: b.tmdb,
                title: b.title.clone(),
                year: b.year,
                poster_hex: None,
                by: Vec::new(),
                mine: false,
                requested_at: 0,
                available: None,
            });
            if entry.poster_hex.is_none() {
                entry.poster_hex = b.poster_hex.clone();
            }
            entry.by.push(b.requester_name.clone());
            entry.mine |= is_mine;
            entry.requested_at = entry.requested_at.max(b.requested_at);
        }
        let mut list: Vec<Entry> = by_work
            .into_values()
            .map(|mut e| {
                e.available = cat.work_cover(&e.work).ok().flatten();
                e
            })
            .collect();
        list.sort_by(|a, b| {
            a.available
                .is_some()
                .cmp(&b.available.is_some())
                .then(b.by.len().cmp(&a.by.len()))
                .then(b.requested_at.cmp(&a.requested_at))
        });
        list
    }

    /// Mes demandes dont l'œuvre vient d'arriver au catalogue : (titre, fiche).
    /// Chacune n'est signalée qu'une fois.
    pub fn fulfilled(&self, cat: &Catalogue) -> Vec<(String, String)> {
        let mut state = self.lock();
        let mut done = Vec::new();
        for m in state.mine.iter_mut().filter(|m| !m.notified) {
            if let Ok(Some(listing)) = cat.work_cover(&m.wish.body.work()) {
                m.notified = true;
                done.push((m.wish.body.title.clone(), listing));
            }
        }
        if !done.is_empty() {
            self.save(&state);
        }
        done
    }
}

fn expired(w: &Wish) -> bool {
    now().saturating_sub(w.body.requested_at) > LIFETIME
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_received_grouped_then_available() {
        let alice = Wishes::in_memory(Identity::generate());
        let bob = Wishes::in_memory(Identity::generate());
        alice
            .add("movie", 603, "Matrix", Some(1999), None, "alice")
            .unwrap();
        bob.add("movie", 603, "Matrix", Some(1999), None, "bob")
            .unwrap();
        // Bob reçoit celle d'Alice, plus une demande trafiquée.
        let mut list = alice.public();
        let mut forged = list[0].clone();
        forged.body.title = "Autre".into();
        list.push(forged);
        bob.receive(list);
        let cat = Catalogue::in_memory().unwrap();
        let board = bob.board(&cat);
        assert_eq!(board.len(), 1);
        assert_eq!(board[0].by.len(), 2);
        assert!(board[0].mine);
        assert!(board[0].available.is_none());
        assert!(bob.fulfilled(&cat).is_empty());
        // Bob relaie la demande d'Alice à d'autres.
        assert_eq!(bob.public().len(), 2);
        bob.withdraw("movie:603");
        assert_eq!(bob.public().len(), 1);
    }
}
