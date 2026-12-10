//! Relais (serveur, Docker/NAS) : clés et contenus envoyés par la connexion
//! directe, chiffrés par le jeton. Couvre le JSON reçu et, après
//! déchiffrement, la lecture des clés du serveur.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::cle_serveur;

const JETON: &str = "jeton-de-fuzzing";

fuzz_target!(|data: &[u8]| {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = cle_serveur::open_from_transport(&value, JETON);
        let _ = cle_serveur::open_bytes_from_transport(&value, JETON);
    }
    if let Ok(value) = cle_serveur::seal_bytes_for_transport(data, JETON) {
        let back = cle_serveur::open_bytes_from_transport(&value, JETON).unwrap();
        assert_eq!(&back[..], data);
        let _ = cle_serveur::open_from_transport(&value, JETON);
    }
});
