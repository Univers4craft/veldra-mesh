//! Relais (serveur, Docker/NAS) : clés et contenus envoyés par la connexion
//! directe, chiffrés par le jeton. Couvre le JSON reçu et, après
//! déchiffrement, la lecture des clés du serveur.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::server_key;

const JETON: &str = "jeton-de-fuzzing";

fuzz_target!(|data: &[u8]| {
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(data) {
        let _ = server_key::open_from_transport(&value, JETON);
        let _ = server_key::open_bytes_from_transport(&value, JETON);
    }
    if let Ok(value) = server_key::seal_bytes_for_transport(data, JETON) {
        let back = server_key::open_bytes_from_transport(&value, JETON).unwrap();
        assert_eq!(&back[..], data);
        let _ = server_key::open_from_transport(&value, JETON);
    }
});
