//! Courrier aux créateurs : lettre reçue d'un autre Veldra (forme, âge, preuve
//! de travail), puis ouverture par le créateur d'un contenu scellé pour lui.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::creator_mail::{self, Letter, Note};
use veldra_core::{seal, Identity};

const NOW: u64 = 1_800_000_000;

fuzz_target!(|data: &[u8]| {
    let creator = Identity::from_secret(&[3u8; 32]);
    if let Ok(letter) = serde_json::from_slice::<Letter>(data) {
        let _ = letter.is_valid(NOW);
        let _ = creator_mail::is_letter_id(&letter.id());
        let _ = Note::open(&creator, &letter);
    }
    if let Some(sealed) = seal::seal(&creator.box_key().public(), data) {
        let letter = Letter {
            sealed: hex::encode(sealed),
            at: NOW,
            nonce: 0,
        };
        let _ = Note::open(&creator, &letter);
    }
});
