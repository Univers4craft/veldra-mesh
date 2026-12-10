//! Sources proposed by the other Veldra Mesh users.
//!
//! Each service serves its own proposals (the sources ticked
//! "Offer to others") on its public server, route `/v1/sources`, and
//! fetches those of peers along with their listings. Every received proposal is
//! verified (signature, address without a personal key) then kept in
//! `proposals.json`. It is shown in Settings > Sources; nothing is
//! added without a click from the user.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::paths;
use veldra_core::proposal::{Proposal, ProposalBody};
use veldra_core::settings::Settings;
use veldra_core::Identity;

use crate::import::text::now;

/// Proposals kept per person, and in total.
const PER_PUBLISHER: usize = 20;
const TOTAL: usize = 500;
/// A proposal that is no longer seen disappears after two weeks.
const FORGET_AFTER: u64 = 14 * 86_400;

#[derive(Clone, Serialize, Deserialize)]
struct Received {
    proposal: Proposal,
    seen_at: u64,
}

/// A proposed source, as displayed: grouped by address.
#[derive(Debug, Serialize, PartialEq)]
pub struct Suggestion {
    pub kind: String,
    pub name: String,
    pub value: String,
    pub category: String,
    /// Nicknames of those who propose it.
    pub by: Vec<String>,
    /// Content source X (proposed only when it is displayed).
    pub adult: bool,
}

pub struct Proposals {
    key: Identity,
    received: Mutex<Vec<Received>>,
}

impl Proposals {
    pub fn new(key: Identity) -> Self {
        let received = std::fs::read(file())
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            key,
            received: Mutex::new(received),
        }
    }

    /// The sources this PC proposes, signed.
    pub fn mine(&self, settings: &Settings) -> Vec<Proposal> {
        settings
            .sources
            .custom
            .iter()
            // A source X is no longer proposed as soon as X is hidden.
            .filter(|s| s.shared && s.enabled && !(s.adult && settings.hide_adult))
            .filter_map(|s| {
                ProposalBody {
                    kind: s.kind.clone(),
                    name: s.name.clone(),
                    value: s.value.clone(),
                    category: s.category.clone(),
                    publisher: self.key.public_key_hex(),
                    publisher_name: if s.pseudo.is_empty() {
                        "Anonyme".into()
                    } else {
                        s.pseudo.clone()
                    },
                    published_at: now(),
                    adult: s.adult,
                }
                .sign(&self.key)
                .ok()
            })
            .collect()
    }

    /// Stores a peer's proposals: its list replaces the previous one.
    pub fn receive(&self, list: Vec<Proposal>) {
        let me = self.key.public_key_hex();
        let mut valid: Vec<Proposal> = list
            .into_iter()
            .filter(|p| p.body.publisher != me && p.verify())
            .collect();
        let Some(publisher) = valid.first().map(|p| p.body.publisher.clone()) else {
            return;
        };
        // A server only serves its own proposals.
        valid.retain(|p| p.body.publisher == publisher);
        valid.truncate(PER_PUBLISHER);
        let mut received = self.received.lock().unwrap_or_else(|e| e.into_inner());
        let at = now();
        received.retain(|r| {
            r.proposal.body.publisher != publisher && at.saturating_sub(r.seen_at) < FORGET_AFTER
        });
        received.extend(valid.into_iter().map(|proposal| Received {
            proposal,
            seen_at: at,
        }));
        let excess = received.len().saturating_sub(TOTAL);
        received.drain(..excess);
        if let Ok(json) = serde_json::to_vec(&*received) {
            let _ = std::fs::write(file(), json);
        }
    }

    /// Proposals to display: without those already in my sources, the most
    /// proposed first.
    pub fn suggestions(&self, settings: &Settings) -> Vec<Suggestion> {
        let received = self.received.lock().unwrap_or_else(|e| e.into_inner());
        let mut by_value: BTreeMap<(String, String), Suggestion> = BTreeMap::new();
        for r in received.iter() {
            let b = &r.proposal.body;
            if settings.sources.custom.iter().any(|c| c.value == b.value)
                || (b.adult && settings.hide_adult)
            {
                continue;
            }
            let entry = by_value
                .entry((b.kind.clone(), b.value.clone()))
                .or_insert_with(|| Suggestion {
                    kind: b.kind.clone(),
                    name: b.name.clone(),
                    value: b.value.clone(),
                    category: b.category.clone(),
                    by: Vec::new(),
                    adult: b.adult,
                });
            entry.by.push(b.publisher_name.clone());
        }
        let mut list: Vec<Suggestion> = by_value.into_values().collect();
        list.sort_by(|a, b| b.by.len().cmp(&a.by.len()).then(a.name.cmp(&b.name)));
        list
    }
}

fn file() -> PathBuf {
    paths::data_dir().join("proposals.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::sources::CustomSource;

    fn with_source(shared: bool, value: &str) -> Settings {
        let mut s = Settings::default();
        s.sources.custom.push(CustomSource {
            id: "src1".into(),
            kind: "archive".into(),
            name: "Films muets".into(),
            value: value.into(),
            category: "film".into(),
            enabled: true,
            shared,
            pseudo: "alice".into(),
            adult: false,
        });
        s
    }

    #[test]
    fn proposed_source_arrives_at_the_other() {
        let alice = Proposals {
            key: Identity::generate(),
            received: Mutex::default(),
        };
        let bob = Proposals {
            key: Identity::generate(),
            received: Mutex::default(),
        };
        assert!(alice.mine(&with_source(false, "silent_films")).is_empty());
        let offered = alice.mine(&with_source(true, "silent_films"));
        assert_eq!(offered.len(), 1);
        bob.received.lock().unwrap().clear();
        // Without writing the file: we test sorting and filtering.
        let mut forged = offered.clone();
        forged[0].body.name = "Autre nom".into();
        let list: Vec<Proposal> = forged.into_iter().chain(offered).collect();
        let valid: Vec<_> = list.into_iter().filter(|p| p.verify()).collect();
        assert_eq!(valid.len(), 1);
        bob.received.lock().unwrap().push(Received {
            proposal: valid[0].clone(),
            seen_at: now(),
        });
        let s = bob.suggestions(&Settings::default());
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].by, ["alice"]);
        // Already in my sources: no longer proposed.
        assert!(bob
            .suggestions(&with_source(false, "silent_films"))
            .is_empty());
    }
}
