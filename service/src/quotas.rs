//! Listing quotas per publishing key.
//!
//! A properly signed listing is no longer enough to enter the catalogue: each key
//! is entitled to a number of listings in total and per day. A key without proof of
//! work (brand new, or from an older version of Veldra Mesh) gets a
//! small quota; a key that presents a stamp (see
//! `veldra_core::key_work`) gets a quota that doubles with each bit. Publishing
//! a lot remains possible, but costs computation once per key: making
//! thousands of keys to flood the network is no longer free.
//!
//! This PC computes the stamp of its own keys itself, in proportion to what
//! it publishes, and attaches it to the listing pages it serves.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::catalogue::Catalogue;

/// Bits of the smallest recognized stamp, and the quotas it gives.
const BASE_BITS: u32 = if cfg!(test) { 6 } else { 20 };
/// Beyond that, no additional quota (10 million listings).
const MAX_BITS: u32 = if cfg!(test) { 10 } else { 30 };
/// Key without a stamp: total and per day.
const FREE_TOTAL: u64 = if cfg!(test) { 5 } else { 2_000 };
const FREE_DAILY: u64 = if cfg!(test) { 3 } else { 500 };
/// Key with a stamp of `BASE_BITS`: total, doubled for each additional bit.
const BASE_TOTAL: u64 = if cfg!(test) { 10 } else { 10_000 };
const DAY: u64 = 24 * 3600;

/// True if a key has paid at least the smallest recognized stamp.
pub fn stamped(bits: u32) -> bool {
    bits >= BASE_BITS
}

/// Listings a key can have on this PC, according to the bits of its stamp.
pub fn total(bits: u32) -> u64 {
    if bits < BASE_BITS {
        FREE_TOTAL
    } else {
        BASE_TOTAL << (bits.min(MAX_BITS) - BASE_BITS)
    }
}

/// New listings accepted per day for a key. Half of the total:
/// a newcomer gets in one day everything that a key of this PC publishes (`bits_for`
/// aims for double).
pub fn daily(bits: u32) -> u64 {
    if bits < BASE_BITS {
        FREE_DAILY
    } else {
        (total(bits) / 2).max(FREE_DAILY)
    }
}

/// Bits to aim for for a key of this PC that publishes `count` listings: enough to
/// publish at least twice as many before having to recompute.
pub fn bits_for(count: u64) -> u32 {
    let wanted = count.saturating_mul(2);
    (BASE_BITS..=MAX_BITS)
        .find(|b| total(*b) >= wanted)
        .unwrap_or(MAX_BITS)
}

/// Listings accepted today, per key (kept in memory: a restart
/// resets the day's counters, the total quota, however, stays).
#[derive(Default)]
pub struct Daily {
    seen: Mutex<HashMap<String, (u64, u64)>>,
}

impl Daily {
    /// True if a new listing from `publisher` can enter the catalogue.
    /// To be called just before `insert`, then `accepted` if it went in.
    pub fn admits(&self, cat: &Catalogue, publisher: &str, now: u64) -> bool {
        let bits = cat.key_work(publisher).ok().flatten().map_or(0, |(_, b)| b);
        let today = self.today(publisher, now);
        today < daily(bits)
            && cat
                .count_by_publisher(publisher)
                .is_ok_and(|n| n < total(bits))
    }

    pub fn accepted(&self, publisher: &str, now: u64) {
        if let Ok(mut seen) = self.seen.lock() {
            let day = now / DAY;
            let entry = seen.entry(publisher.to_owned()).or_insert((day, 0));
            if entry.0 != day {
                *entry = (day, 0);
            }
            entry.1 += 1;
            // No endless growth: we forget past days.
            if seen.len() > 100_000 {
                seen.retain(|_, (d, _)| *d == day);
            }
        }
    }

    fn today(&self, publisher: &str, now: u64) -> u64 {
        self.seen
            .lock()
            .ok()
            .and_then(|s| s.get(publisher).copied())
            .filter(|(day, _)| *day == now / DAY)
            .map_or(0, |(_, n)| n)
    }
}

/// Computes (outside the catalogue lock) the stamps that are missing for the keys of
/// this PC. A few seconds for a small sharer, a minute or two for
/// hundreds of thousands of listings, only once per tier.
pub fn refresh_own(catalogue: &Mutex<Catalogue>) {
    let todo: Vec<(String, u32)> = {
        let Ok(cat) = catalogue.lock() else { return };
        cat.own_publishers()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(publisher, count)| {
                let want = bits_for(count);
                let have = cat
                    .key_work(&publisher)
                    .ok()
                    .flatten()
                    .map_or(0, |(_, b)| b);
                (have < want).then_some((publisher, want))
            })
            .collect()
    };
    for (publisher, bits) in todo {
        if let Some(nonce) = veldra_core::key_work::mine(&publisher, bits) {
            if let Ok(cat) = catalogue.lock() {
                let _ = cat.record_key_work(&publisher, nonce);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quota_doubles_with_each_bit() {
        assert_eq!(total(0), FREE_TOTAL);
        assert_eq!(total(BASE_BITS - 1), FREE_TOTAL);
        assert_eq!(total(BASE_BITS), BASE_TOTAL);
        assert_eq!(total(BASE_BITS + 3), BASE_TOTAL * 8);
        assert_eq!(total(64), total(MAX_BITS));
        assert!(daily(0) < daily(BASE_BITS + 2));
    }

    #[test]
    fn target_tier_for_own_keys() {
        assert_eq!(bits_for(0), BASE_BITS);
        assert_eq!(bits_for(BASE_TOTAL / 2), BASE_BITS);
        assert_eq!(bits_for(BASE_TOTAL / 2 + 1), BASE_BITS + 1);
        assert_eq!(bits_for(u64::MAX), MAX_BITS);
    }

    #[test]
    fn daily_counter() {
        let d = Daily::default();
        let now = 10 * DAY + 5;
        for _ in 0..3 {
            d.accepted("k", now);
        }
        assert_eq!(d.today("k", now), 3);
        assert_eq!(d.today("k", now + DAY), 0);
        assert_eq!(d.today("autre", now), 0);
    }
}
