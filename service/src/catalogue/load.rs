//! Load check (stage 5 of the test chain, see tools/chain/README.md): fills a
//! catalogue file with many varied, signed listings, as a PC that has been on
//! the mesh for months would hold. The chain then starts a real `veldrad`
//! on it and measures search times and memory through the local API.
//!
//! Not part of the usual tests (ignored); run by hand with:
//!   VELDRA_LOAD_DB=<path>/catalogue.sqlite3 VELDRA_LOAD_COUNT=100000 \
//!   cargo test --release -p veldrad fill_catalogue_for_load_check -- --ignored --nocapture

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Instant;

use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION};
use veldra_core::Identity;

use super::{Catalogue, SearchQuery};

const WORDS: &[&str] = &[
    "night",
    "city",
    "river",
    "ghost",
    "winter",
    "storm",
    "garden",
    "silver",
    "empire",
    "shadow",
    "ocean",
    "train",
    "forest",
    "mirror",
    "island",
    "secret",
    "glass",
    "fire",
    "desert",
    "moon",
    "voyage",
    "lumière",
    "maison",
    "chemin",
    "étoile",
    "mémoire",
    "hiver",
    "rouge",
    "noir",
    "dernier",
    "premier",
    "retour",
    "nuit",
    "ville",
    "rivière",
    "jardin",
    "promesse",
    "silence",
    "frontière",
    "orage",
    "cristal",
    "légende",
    "tempête",
    "royaume",
    "horizon",
    "éclipse",
];
const TAGS: &[&str] = &[
    "drame",
    "comédie",
    "action",
    "documentaire",
    "animation",
    "jazz",
    "rock",
    "roman",
    "science",
];
const RESOLUTIONS: &[&str] = &["720p", "1080p", "2160p", "480p"];

/// Small deterministic generator (same catalogue on every run).
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn pick<'a>(&mut self, list: &[&'a str]) -> &'a str {
        list[(self.next() % list.len() as u64) as usize]
    }
}

/// Listing number `i`: title of 2 to 4 words, category, year, details.
fn body(i: u64, rng: &mut Rng, key: &Identity, now: u64) -> ListingBody {
    let words = 2 + rng.next() % 3;
    let title = (0..words)
        .map(|_| rng.pick(WORDS))
        .collect::<Vec<_>>()
        .join(" ");
    let category = Category::ALL[(rng.next() % Category::ALL.len() as u64) as usize];
    let hash = format!("{:040x}", (i as u128) << 64 | rng.next() as u128);
    let mut details = BTreeMap::new();
    details.insert("resolution".to_owned(), rng.pick(RESOLUTIONS).to_owned());
    ListingBody {
        version: FORMAT_VERSION,
        category,
        // The number keeps titles unique (no merging of "duplicates").
        title: format!("{title} {i}"),
        year: Some(1950 + (rng.next() % 76) as u16),
        description: format!("Load check listing {i}: {title}."),
        tags: vec![rng.pick(TAGS).to_owned()],
        details,
        external_ids: BTreeMap::new(),
        size_bytes: (50 + rng.next() % 8_000) * 1024 * 1024,
        magnet: Some(format!("magnet:?xt=urn:btih:{hash}&dn=load-{i}")),
        image_hex: None,
        licence: String::new(),
        publisher: key.public_key_hex(),
        publisher_name: format!("Sharer{}", i % 500),
        published_at: now.saturating_sub(i * 60),
    }
}

#[test]
#[ignore = "load check: run by tools/chain (stage 5)"]
fn fill_catalogue_for_load_check() {
    let path: PathBuf = std::env::var_os("VELDRA_LOAD_DB")
        .expect("VELDRA_LOAD_DB: catalogue file to fill")
        .into();
    let count: u64 = std::env::var("VELDRA_LOAD_COUNT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100_000);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).unwrap();
    }
    let catalogue = Catalogue::open(&path).unwrap();
    // 500 sharers, as on a busy mesh (and no quota hit by a single key).
    let keys: Vec<Identity> = (0..500).map(|_| Identity::generate()).collect();
    let now = crate::import::text::now();
    let mut rng = Rng(0x5EED_1234_ABCD_0001);
    let start = Instant::now();
    let mut refused = 0u64;
    for i in 0..count {
        let key = &keys[(i % keys.len() as u64) as usize];
        let listing = body(i, &mut rng, key, now).sign(key).unwrap();
        if catalogue.insert(&listing, "pair").is_err() {
            refused += 1;
        }
        if (i + 1) % 10_000 == 0 {
            println!(
                "load: {} listings, {:.0} s",
                i + 1,
                start.elapsed().as_secs_f64()
            );
        }
    }
    let secs = start.elapsed().as_secs_f64();
    let q = SearchQuery {
        query: String::new(),
        sort: "recent".into(),
        limit: 1,
        ..Default::default()
    };
    let total = catalogue.search(&q).map(|r| r.total).unwrap_or(0);
    // Everything in the main file: the chain copies only that one.
    catalogue.checkpoint().unwrap();
    println!(
        "load: {count} listings inserted in {secs:.0} s ({:.0}/s), {refused} refused, {total} in the catalogue",
        count as f64 / secs
    );
    assert!(
        refused * 100 <= count,
        "more than 1 % of the listings refused ({refused})"
    );
    assert!(
        total as u64 * 100 >= count * 95,
        "catalogue holds {total} listings, expected about {count}"
    );
}
