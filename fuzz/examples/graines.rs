//! Écrit les graines du corpus (objets valides) dans fuzz/corpus/<cible>/,
//! pour que le fuzzing parte de vraies fiches, messages et archives.
//!
//!   cargo run --example graines
use std::collections::BTreeMap;
use std::fs;

use veldra_core::shop::zip;
use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
use veldra_core::messaging::{ChatMessage, DirectMessage, Presence};
use veldra_core::{server_key, Identity};

const NOW: u64 = 1_800_000_000;

fn graine(cible: &str, nom: &str, octets: &[u8]) {
    let dir = format!("corpus/{cible}");
    fs::create_dir_all(&dir).unwrap();
    fs::write(format!("{dir}/graine-{nom}"), octets).unwrap();
}

fn main() {
    let alice = Identity::from_secret(&[1u8; 32]);
    let moi = Identity::from_secret(&[7u8; 32]);

    let fiche = ListingBody {
        version: FORMAT_VERSION,
        category: Category::Film,
        title: "Nosferatu".into(),
        year: Some(1922),
        description: "Film muet.".into(),
        tags: vec!["horreur".into()],
        details: BTreeMap::from([("duree".into(), "94 min".into())]),
        external_ids: BTreeMap::from([("tmdb".into(), "653".into())]),
        size_bytes: 1_000,
        magnet: Some(format!("magnet:?xt=urn:btih:{}", "a".repeat(40))),
        image_hex: None,
        licence: "Domaine public".into(),
        publisher: alice.public_key_hex(),
        publisher_name: "alice".into(),
        published_at: NOW,
    }
    .sign(&alice)
    .unwrap();
    graine("fiche", "film", &serde_json::to_vec(&fiche).unwrap());

    let presence = Presence::new(&alice, "alice", "fr", "noeud", NOW);
    graine("messages", "presence", &serde_json::to_vec(&presence).unwrap());
    let salon = ChatMessage::new(&alice, "alice", "fr", "Bonjour", None, NOW).unwrap();
    graine("messages", "salon", &serde_json::to_vec(&salon).unwrap());
    let prive =
        DirectMessage::new(&alice, "alice", &moi.public_key_hex(), "Salut", None, NOW).unwrap();
    graine("messages", "prive", &serde_json::to_vec(&prive).unwrap());

    let note = serde_json::json!({ "text": "Merci !", "images": [], "version": "0.3.14", "at": NOW });
    graine("courrier", "mot", note.to_string().as_bytes());
    graine(
        "courrier",
        "lettre",
        serde_json::json!({ "sealed": "00".repeat(80), "at": NOW, "nonce": 0 })
            .to_string()
            .as_bytes(),
    );

    let cles = serde_json::json!({ "created_at": NOW, "host": "nas", "fingerprint": "", "files": {} });
    graine("relais", "cles", cles.to_string().as_bytes());
    let transport = server_key::seal_bytes_for_transport(b"{}", "jeton-de-fuzzing").unwrap();
    graine("relais", "transport", transport.to_string().as_bytes());

    let manifeste = br#"{"id":"theme-sombre","name":"Sombre","version":"1.0.0","kind":"theme"}"#;
    for (nom, compresse) in [("stocke", false), ("compresse", true)] {
        let archive = zip::write(
            &[("manifest.json", manifeste), ("theme.css", b":root{--fond:#000}")],
            compresse,
        );
        graine("boutique_zip", nom, &archive);
    }

    let torrent = b"d8:announce30:http://tracker.example/announce4:infod6:lengthi1000e4:name8:film.mkv12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
    graine("bencode", "public", torrent);
    let prive = b"d4:infod6:lengthi1e4:name1:a12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaa7:privatei1eee";
    graine("bencode", "prive", prive);

    for (i, cible) in ["review", "wish", "proposal", "complement", "claim", "revocations", "release", "item"]
        .iter()
        .enumerate()
    {
        let mut octets = vec![i as u8];
        octets.extend_from_slice(b"{}");
        graine("signes", cible, &octets);
    }
    println!("graines écrites dans fuzz/corpus/");
}
