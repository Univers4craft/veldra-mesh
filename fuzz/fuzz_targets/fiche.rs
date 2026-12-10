//! Fiche du catalogue reçue d'un pair : JSON quelconque, puis vérification
//! (forme, plafonds, signature). Ne doit jamais paniquer ; une fiche acceptée
//! doit le rester après un aller-retour JSON.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::listing::Listing;

fuzz_target!(|data: &[u8]| {
    let Ok(fiche) = serde_json::from_slice::<Listing>(data) else {
        return;
    };
    let _ = fiche.id();
    let _ = veldra_core::genres::genres_of(&fiche.body);
    if fiche.verify().is_ok() {
        let again: Listing = serde_json::from_slice(&serde_json::to_vec(&fiche).unwrap()).unwrap();
        assert!(again.verify().is_ok(), "fiche valide refusée après aller-retour");
    }
});
