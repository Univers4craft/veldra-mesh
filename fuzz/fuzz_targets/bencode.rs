//! .torrent reçu (pair, flux RSS, import) : lecture bencode, torrent privé,
//! retrait des trackers. Le module du service est repris tel quel.
#![no_main]

#[allow(dead_code)]
#[path = "../../service/src/bencode.rs"]
mod bencode;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = bencode::decode(data);
    let _ = bencode::is_private(data);
    if let Ok(stripped) = bencode::strip_trackers(data) {
        // La copie sans trackers reste un .torrent lisible et public.
        assert!(bencode::decode(&stripped).is_ok(), "copie sans trackers illisible");
        assert!(!bencode::is_private(&stripped).unwrap(), "copie devenue privée");
    }
});
