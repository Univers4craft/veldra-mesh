//! Chaînes suivies : les partageurs que l'on suit, par leur clé de
//! publication (pas leur pseudo, que n'importe qui peut prendre). Le tour
//! de l'accueil prévient quand l'un d'eux publie ; « vu » remet à zéro
//! le compte de nouveautés. Tout reste sur ce PC, dans `chaines.json` :
//! personne ne sait qui suit qui.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use crate::catalogue::{fingerprint_hex, masked, Catalogue};

/// Chaînes suivies au plus.
pub const MAX: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Channel {
    /// Clé de publication (64 caractères hexadécimaux).
    pub publisher: String,
    /// Pseudo au moment du suivi (le plus récent est relu dans le catalogue).
    pub name: String,
    /// Suivi depuis (secondes).
    pub at: u64,
    /// Prévenir quand il publie.
    #[serde(default = "yes")]
    pub notify: bool,
    /// Dernière visite de la chaîne : les fiches arrivées après sont « nouvelles ».
    #[serde(default)]
    pub seen_at: u64,
    /// Dernière notification envoyée.
    #[serde(default)]
    pub notified_at: u64,
}

fn yes() -> bool {
    true
}

/// Une chaîne pour l'interface : ce qu'on garde, plus ce que dit le catalogue.
#[derive(Debug, Serialize)]
pub struct ChannelView {
    #[serde(flatten)]
    pub channel: Channel,
    pub fingerprint: String,
    #[serde(rename = "fiches")]
    pub listings: u32,
    pub last_added: Option<u64>,
    /// Fiches arrivées depuis la dernière visite.
    pub fresh: u32,
}

pub struct Channels {
    list: Mutex<Vec<Channel>>,
    file: Option<PathBuf>,
}

impl Channels {
    pub fn open(file: PathBuf) -> Self {
        let list = std::fs::read(&file)
            .ok()
            .and_then(|raw| serde_json::from_slice(&raw).ok())
            .unwrap_or_default();
        Self {
            list: Mutex::new(list),
            file: Some(file),
        }
    }

    #[cfg(test)]
    pub fn in_memory() -> Self {
        Self {
            list: Mutex::default(),
            file: None,
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Channel>> {
        self.list.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save(&self, list: &[Channel]) {
        let Some(file) = &self.file else { return };
        match serde_json::to_vec(list) {
            Ok(json) => {
                if let Err(e) = fsutil::write_private(file, &json) {
                    eprintln!("chaînes suivies non enregistrées : {e}");
                }
            }
            Err(e) => eprintln!("chaînes suivies non enregistrées : {e}"),
        }
    }

    #[cfg(test)]
    pub fn keys(&self) -> Vec<String> {
        self.lock().iter().map(|c| c.publisher.clone()).collect()
    }

    #[cfg(test)]
    pub fn is_followed(&self, publisher: &str) -> bool {
        self.lock().iter().any(|c| c.publisher == publisher)
    }

    /// Suit `publisher`. Ses fiches déjà là ne comptent pas comme nouvelles.
    pub fn add(&self, publisher: &str, name: &str, now: u64) -> Result<(), String> {
        let publisher = publisher.to_ascii_lowercase();
        if !masked::is_key(&publisher) {
            return Err("Partageur inconnu.".into());
        }
        let mut list = self.lock();
        if list.iter().any(|c| c.publisher == publisher) {
            return Ok(());
        }
        if list.len() >= MAX {
            return Err(format!("{MAX} chaînes suivies au plus."));
        }
        list.push(Channel {
            publisher,
            name: name.chars().take(80).collect(),
            at: now,
            notify: true,
            seen_at: now,
            notified_at: now,
        });
        self.save(&list);
        Ok(())
    }

    pub fn remove(&self, publisher: &str) -> bool {
        let mut list = self.lock();
        let before = list.len();
        list.retain(|c| c.publisher != publisher);
        let removed = list.len() != before;
        if removed {
            self.save(&list);
        }
        removed
    }

    pub fn set_notify(&self, publisher: &str, on: bool) -> bool {
        let mut list = self.lock();
        let Some(c) = list.iter_mut().find(|c| c.publisher == publisher) else {
            return false;
        };
        c.notify = on;
        self.save(&list);
        true
    }

    /// La chaîne (ou toutes) a été vue : plus de nouveautés à compter.
    pub fn mark_seen(&self, publisher: Option<&str>, now: u64) {
        let mut list = self.lock();
        for c in list
            .iter_mut()
            .filter(|c| publisher.is_none_or(|p| p == c.publisher))
        {
            c.seen_at = now;
        }
        self.save(&list);
    }

    pub fn view(&self, cat: &Catalogue) -> Vec<ChannelView> {
        let list = self.lock().clone();
        list.into_iter()
            .map(|mut channel| {
                let summary = cat
                    .publisher_summary(&channel.publisher)
                    .unwrap_or_default();
                if let Some(name) = summary.name {
                    channel.name = name;
                }
                let fresh = cat
                    .publisher_arrived_since(&channel.publisher, channel.seen_at)
                    .map(|a| a.count)
                    .unwrap_or(0);
                ChannelView {
                    fingerprint: fingerprint_hex(&channel.publisher),
                    listings: summary.listings,
                    last_added: summary.last_added,
                    fresh,
                    channel,
                }
            })
            .collect()
    }

    /// Tour de l'accueil : pour chaque chaîne à prévenir qui a publié depuis
    /// la dernière notification, (pseudo, nombre, fiche la plus récente).
    pub fn check(&self, cat: &Catalogue, now: u64) -> Vec<(String, u32, Option<String>)> {
        let mut list = self.lock();
        let mut found = Vec::new();
        for c in list.iter_mut().filter(|c| c.notify) {
            let Ok(arrived) = cat.publisher_arrived_since(&c.publisher, c.notified_at) else {
                continue;
            };
            if arrived.count == 0 {
                continue;
            }
            c.notified_at = now;
            let listing = arrived.latest.map(|(id, _)| id);
            found.push((c.name.clone(), arrived.count, listing));
        }
        if !found.is_empty() {
            self.save(&list);
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

    #[test]
    fn follow_and_unfollow() {
        let c = Channels::in_memory();
        assert!(c.add("pas-une-cle", "x", 1).is_err());
        c.add(&KEY.to_uppercase(), "Lecteur_77", 10).unwrap();
        // Deux fois : une seule chaîne.
        c.add(KEY, "Lecteur_77", 11).unwrap();
        assert_eq!(c.keys(), vec![KEY.to_string()]);
        assert!(c.is_followed(KEY));
        assert!(c.set_notify(KEY, false));
        assert!(!c.lock()[0].notify);
        assert!(c.remove(KEY));
        assert!(!c.remove(KEY));
    }

    #[test]
    fn news_and_notifications() {
        let cat = Catalogue::in_memory().unwrap();
        let c = Channels::in_memory();
        c.add(KEY, "Lecteur_77", 100).unwrap();
        // Rien dans le catalogue : rien à signaler.
        assert!(c.check(&cat, 200).is_empty());
        cat.insert_bare_for_test("f1", "Metropolis", KEY, "Lecteur_77", 150);
        let found = c.check(&cat, 200);
        assert_eq!(found, vec![("Lecteur_77".into(), 1, Some("f1".into()))]);
        // Une seule fois.
        assert!(c.check(&cat, 300).is_empty());
        let view = c.view(&cat);
        assert_eq!(view[0].listings, 1);
        assert_eq!(view[0].fresh, 1);
        c.mark_seen(None, 400);
        assert_eq!(c.view(&cat)[0].fresh, 0);
    }
}
