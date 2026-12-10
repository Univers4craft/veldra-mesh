//! Messagerie : présence et messages de salon (en clair sur le maillage),
//! messages privés (scellés). Le contenu du fuzzing est scellé pour une clé
//! connue afin d'atteindre la lecture et les contrôles après déchiffrement ;
//! l'ouverture d'octets bruts est aussi essayée.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::messaging::{ChatMessage, DirectMessage, Presence};
use veldra_core::seal::{self, BoxKey};
use veldra_core::Identity;

const NOW: u64 = 1_800_000_000;

fuzz_target!(|data: &[u8]| {
    if let Ok(p) = serde_json::from_slice::<Presence>(data) {
        let _ = p.is_valid(NOW);
    }
    if let Ok(m) = serde_json::from_slice::<ChatMessage>(data) {
        let _ = m.is_valid(NOW);
    }
    let me = Identity::from_secret(&[7u8; 32]);
    let key = me.box_key();
    let _ = key.open(data);
    if let Some(sealed) = seal::seal(&key.public(), data) {
        let _ = DirectMessage::open_with(&key, &me.public_key_hex(), &sealed);
    }
    let _ = BoxKey::from_bytes([9u8; 32]).open(data);
});
