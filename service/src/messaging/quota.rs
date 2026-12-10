//! Quotas for private mail received from other services, over a sliding
//! hour (in five-minute slices): by origin (/24 block of the
//! service that brings it) and by recipient on this PC. A service that
//! floods sees its letters refused; those of the others always go through,
//! unless the recipient itself is the one being flooded.

use std::collections::HashMap;
use std::net::Ipv4Addr;

const WINDOW: u64 = 3600;
const SLOT: u64 = 300;
/// Per origin and per hour.
const PER_SOURCE_LETTERS: u32 = 300;
const PER_SOURCE_BYTES: u64 = 64 * 1024 * 1024;
/// Per recipient and per hour, all origins combined.
const PER_RECIPIENT_LETTERS: u32 = 1_000;
const PER_RECIPIENT_BYTES: u64 = 128 * 1024 * 1024;
/// Counters kept at most (the oldest go).
const MAX_KEYS: usize = 10_000;

#[derive(Default)]
struct Usage {
    /// (tranche, lettres, octets)
    slots: Vec<(u64, u32, u64)>,
}

impl Usage {
    fn totals(&mut self, now: u64) -> (u32, u64) {
        let oldest = now.saturating_sub(WINDOW) / SLOT;
        self.slots.retain(|(slot, _, _)| *slot > oldest);
        self.slots
            .iter()
            .fold((0, 0), |(l, b), (_, sl, sb)| (l + sl, b + sb))
    }

    fn add(&mut self, now: u64, bytes: u64) {
        let slot = now / SLOT;
        match self.slots.last_mut() {
            Some((s, l, b)) if *s == slot => {
                *l += 1;
                *b += bytes;
            }
            _ => self.slots.push((slot, 1, bytes)),
        }
    }

    fn last(&self) -> u64 {
        self.slots.last().map_or(0, |(s, _, _)| *s)
    }
}

/// Origin of a letter: the /24 block of an IPv4 address (a single
/// machine does not get around its quota by changing to a neighboring address). Another
/// transport (peer identifier...) can give its own key.
pub fn source_of(ip: Ipv4Addr) -> String {
    let [a, b, c, _] = ip.octets();
    format!("{a}.{b}.{c}.0/24")
}

/// Hourly caps: by origin, then by recipient (or, for
/// listing rooms, by author).
#[derive(Clone, Copy)]
pub struct Limits {
    pub per_source_letters: u32,
    pub per_source_bytes: u64,
    pub per_recipient_letters: u32,
    pub per_recipient_bytes: u64,
}

/// Private mail.
const DIRECT: Limits = Limits {
    per_source_letters: PER_SOURCE_LETTERS,
    per_source_bytes: PER_SOURCE_BYTES,
    per_recipient_letters: PER_RECIPIENT_LETTERS,
    per_recipient_bytes: PER_RECIPIENT_BYTES,
};

pub struct Quota {
    limits: Limits,
    sources: HashMap<String, Usage>,
    recipients: HashMap<String, Usage>,
}

impl Default for Quota {
    fn default() -> Self {
        Self::new(DIRECT)
    }
}

impl Quota {
    pub fn new(limits: Limits) -> Self {
        Self {
            limits,
            sources: HashMap::new(),
            recipients: HashMap::new(),
        }
    }

    /// True if the letter goes through; it is then counted.
    pub fn allow(&mut self, from: &str, to: &str, bytes: usize, now: u64) -> bool {
        let bytes = bytes as u64;
        let l = self.limits;
        let source = self.sources.entry(from.to_owned()).or_default();
        let (sl, sb) = source.totals(now);
        if sl >= l.per_source_letters || sb + bytes > l.per_source_bytes {
            return false;
        }
        let recipient = self.recipients.entry(to.to_owned()).or_default();
        let (rl, rb) = recipient.totals(now);
        if rl >= l.per_recipient_letters || rb + bytes > l.per_recipient_bytes {
            return false;
        }
        recipient.add(now, bytes);
        if let Some(source) = self.sources.get_mut(from) {
            source.add(now, bytes);
        }
        self.forget_old(now);
        true
    }

    fn forget_old(&mut self, now: u64) {
        let oldest = now.saturating_sub(WINDOW) / SLOT;
        if self.sources.len() > MAX_KEYS {
            self.sources.retain(|_, u| u.last() > oldest);
        }
        if self.recipients.len() > MAX_KEYS {
            self.recipients.retain(|_, u| u.last() > oldest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_origin_limited_the_others_pass() {
        let mut q = Quota::default();
        let flood = Ipv4Addr::new(198, 51, 100, 9);
        let now = 1_000_000;
        for _ in 0..PER_SOURCE_LETTERS {
            assert!(q.allow(&source_of(flood), "alice", 10, now));
        }
        assert!(!q.allow(&source_of(flood), "bob", 10, now));
        // Same /24 block: same origin.
        assert!(!q.allow(&source_of(Ipv4Addr::new(198, 51, 100, 10)), "bob", 10, now));
        assert!(q.allow(&source_of(Ipv4Addr::new(192, 0, 2, 1)), "bob", 10, now));
        // An hour later, the origin starts again from zero.
        assert!(q.allow(&source_of(flood), "bob", 10, now + WINDOW + SLOT));
    }

    #[test]
    fn one_recipient_limited() {
        let mut q = Quota::default();
        let now = 5_000_000;
        let mut sent = 0;
        for n in 0..2_000u32 {
            let ip = Ipv4Addr::from(0x0a00_0000 + (n << 8));
            sent += u32::from(q.allow(&source_of(ip), "alice", 10, now));
        }
        assert_eq!(sent, PER_RECIPIENT_LETTERS);
        assert!(!q.allow(&source_of(Ipv4Addr::new(10, 255, 0, 1)), "alice", 10, now));
        assert!(q.allow(&source_of(Ipv4Addr::new(10, 255, 0, 1)), "bob", 10, now));
        assert!(!q.allow(
            &source_of(Ipv4Addr::new(10, 255, 1, 1)),
            "carol",
            PER_SOURCE_BYTES as usize + 1,
            now
        ));
    }
}
