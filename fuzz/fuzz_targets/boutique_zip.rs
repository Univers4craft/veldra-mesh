//! Boutique : archive .zip d'un module reçue du maillage (table, chemins,
//! décompression), manifeste et type de paquet.
#![no_main]

use libfuzzer_sys::fuzz_target;
use veldra_core::boutique::{plugin, sniff, zip};

fuzz_target!(|data: &[u8]| {
    let _ = sniff(data);
    let _ = plugin::read_manifest(data);
    let Ok(archive) = zip::Archive::parse(data) else {
        return;
    };
    let paths: Vec<String> = archive.entries.keys().take(16).cloned().collect();
    for path in paths {
        assert!(zip::path_ok(&path), "chemin refusé accepté dans l'archive : {path:?}");
        let _ = archive.read(&path);
        let _ = plugin::read_file(data, &path);
    }
});
