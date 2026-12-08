//! Quotas de fiches par clé de publication.
//!
//! Une fiche bien signée ne suffit plus pour entrer au catalogue : chaque clé
//! a droit à un nombre de fiches au total et par jour. Une clé sans preuve de
//! travail (toute neuve, ou d'une ancienne version de Veldra Mesh) reçoit un
//! petit quota ; une clé qui présente un tampon (voir
//! `veldra_core::key_work`) reçoit un quota qui double à chaque bit. Publier
//! beaucoup reste possible, mais coûte du calcul une fois par clé : fabriquer
//! des milliers de clés pour inonder le réseau n'est plus gratuit.
//!
//! Ce PC calcule lui-même le tampon de ses propres clés, à la mesure de ce
//! qu'il publie, et le joint aux pages de fiches qu'il sert.

use std::collections::HashMap;
use std::sync::Mutex;

use crate::catalogue::Catalogue;

/// Bits du plus petit tampon reconnu, et quotas qu'il donne.
const BASE_BITS: u32 = if cfg!(test) { 6 } else { 20 };
/// Au-delà, plus de quota supplémentaire (10 millions de fiches).
const MAX_BITS: u32 = if cfg!(test) { 10 } else { 30 };
/// Clé sans tampon : total et par jour.
const FREE_TOTAL: u64 = if cfg!(test) { 5 } else { 2_000 };
const FREE_DAILY: u64 = if cfg!(test) { 3 } else { 500 };
/// Clé avec un tampon de `BASE_BITS` : total, doublé à chaque bit de plus.
const BASE_TOTAL: u64 = if cfg!(test) { 10 } else { 10_000 };
const DAY: u64 = 24 * 3600;

/// Vrai si une clé a payé au moins le plus petit tampon reconnu.
pub fn stamped(bits: u32) -> bool {
    bits >= BASE_BITS
}

/// Fiches qu'une clé peut avoir sur ce PC, selon les bits de son tampon.
pub fn total(bits: u32) -> u64 {
    if bits < BASE_BITS {
        FREE_TOTAL
    } else {
        BASE_TOTAL << (bits.min(MAX_BITS) - BASE_BITS)
    }
}

/// Nouvelles fiches acceptées par jour pour une clé. La moitié du total :
/// un nouveau venu reçoit tout ce qu'une clé de ce PC publie (`bits_for`
/// vise le double) en une journée.
pub fn daily(bits: u32) -> u64 {
    if bits < BASE_BITS {
        FREE_DAILY
    } else {
        (total(bits) / 2).max(FREE_DAILY)
    }
}

/// Bits à viser pour une clé de ce PC qui publie `count` fiches : de quoi en
/// publier au moins deux fois plus avant de devoir recalculer.
pub fn bits_for(count: u64) -> u32 {
    let wanted = count.saturating_mul(2);
    (BASE_BITS..=MAX_BITS)
        .find(|b| total(*b) >= wanted)
        .unwrap_or(MAX_BITS)
}

/// Fiches acceptées aujourd'hui, par clé (gardé en mémoire : un redémarrage
/// remet les compteurs du jour à zéro, le quota total, lui, reste).
#[derive(Default)]
pub struct Daily {
    seen: Mutex<HashMap<String, (u64, u64)>>,
}

impl Daily {
    /// Vrai si une nouvelle fiche de `publisher` peut entrer au catalogue.
    /// À appeler juste avant `insert`, puis `accepted` si elle est entrée.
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
            // Pas de croissance sans fin : on oublie les jours passés.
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

/// Calcule (hors verrou du catalogue) les tampons qui manquent aux clés de
/// ce PC. Quelques secondes pour un petit partageur, une minute ou deux pour
/// des centaines de milliers de fiches, une seule fois par palier.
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
    fn quota_double_a_chaque_bit() {
        assert_eq!(total(0), FREE_TOTAL);
        assert_eq!(total(BASE_BITS - 1), FREE_TOTAL);
        assert_eq!(total(BASE_BITS), BASE_TOTAL);
        assert_eq!(total(BASE_BITS + 3), BASE_TOTAL * 8);
        assert_eq!(total(64), total(MAX_BITS));
        assert!(daily(0) < daily(BASE_BITS + 2));
    }

    #[test]
    fn palier_vise_pour_ses_propres_cles() {
        assert_eq!(bits_for(0), BASE_BITS);
        assert_eq!(bits_for(BASE_TOTAL / 2), BASE_BITS);
        assert_eq!(bits_for(BASE_TOTAL / 2 + 1), BASE_BITS + 1);
        assert_eq!(bits_for(u64::MAX), MAX_BITS);
    }

    #[test]
    fn compteur_du_jour() {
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
