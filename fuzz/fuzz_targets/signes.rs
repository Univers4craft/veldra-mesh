//! Objets signés qui circulent sur le maillage (DHT, Iroh) : avis, souhaits,
//! propositions, compléments, pseudos, révocations de la boutique, manifeste
//! de mise à jour. Le premier octet choisit le type, le reste est le JSON.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::{boutique, complement, proposal, registry, release, review, wish};

fn check<T: serde::de::DeserializeOwned>(json: &[u8], verify: impl Fn(&T) -> bool) {
    if let Ok(value) = serde_json::from_slice::<T>(json) {
        let _ = verify(&value);
    }
}

fuzz_target!(|data: &[u8]| {
    let Some((&kind, json)) = data.split_first() else {
        return;
    };
    match kind % 8 {
        0 => check::<review::Review>(json, |v| v.verify().is_ok()),
        1 => check::<wish::Wish>(json, |v| v.verify()),
        2 => check::<proposal::Proposal>(json, |v| v.verify()),
        3 => check::<complement::Complement>(json, |v| v.verify().is_ok()),
        4 => check::<registry::Claim>(json, |v| v.verify()),
        5 => check::<boutique::revocation::Revocations>(json, |v| v.verify()),
        6 => check::<release::Release>(json, |v| v.verify().is_ok()),
        _ => check::<boutique::Item>(json, |v| v.verify()),
    }
});
