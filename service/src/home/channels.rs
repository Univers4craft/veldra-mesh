//! Followed channels: the sharers one follows, by their publication
//! key (not their nickname, which anyone can take). The home
//! round notifies when one of them publishes; "seen" resets
//! the count of new items. Everything stays on this PC, in `chaines.json`:
//! nobody knows who follows whom.

use std::path::PathBuf;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};
use veldra_core::fsutil;

use crate::catalogue::{fingerprint_hex, masked, Catalogue};

/// Followed channels at most.
pub const MAX: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Channel {
    /// Publication key (64 hexadecimal characters).
    pub publisher: String,
    /// Nickname at the time of following (the most recent one is re-read from the catalogue).
    pub name: String,
    /// Following since (seconds).
    pub at: u64,
    /// Notify when it publishes.
    #[serde(default = "yes")]
    pub notify: bool,
    /// Last visit to the channel: listings arriving after are "new".
    #[serde(default)]
    pub seen_at: u64,
    /// Last notification sent.
    #[serde(default)]
    pub notified_at: u64,
}

fn yes() -> bool {
    true
}

/// A channel for the interface: what is kept, plus what the catalogue says.
#[derive(Debug, Serialize)]
pub struct ChannelView {
    #[serde(flatten)]
    pub channel: Channel,
    pub fingerprint: String,
    #[serde(rename = "fiches")]
    pub listings: u32,
    pub last_added: Option<u64>,
    /// Listings arrived since the last visit.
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
                    eprintln!("followed channels not saved: {e}");
                }
            }
            Err(e) => eprintln!("followed channels not saved: {e}"),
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

    /// Follows `publisher`. Its listings already there do not count as new.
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

    /// The channel (or all) has been seen: no more new items to count.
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

    /// Home round: for each channel to notify that has published since
    /// the last notification, (nickname, count, most recent listing).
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
        // Twice: a single channel.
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
        // Nothing in the catalogue: nothing to report.
        assert!(c.check(&cat, 200).is_empty());
        cat.insert_bare_for_test("f1", "Metropolis", KEY, "Lecteur_77", 150);
        let found = c.check(&cat, 200);
        assert_eq!(found, vec![("Lecteur_77".into(), 1, Some("f1".into()))]);
        // Once.
        assert!(c.check(&cat, 300).is_empty());
        let view = c.view(&cat);
        assert_eq!(view[0].listings, 1);
        assert_eq!(view[0].fresh, 1);
        c.mark_seen(None, 400);
        assert_eq!(c.view(&cat)[0].fresh, 0);
    }
}
