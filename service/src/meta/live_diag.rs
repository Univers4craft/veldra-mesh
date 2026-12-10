//! Live measurement, on real names, of what the info sources
//! find. File `VELDRA_DIAG_META`: lines "category <tab> has_image
//! <tab> has_desc <tab> name" (format of the export made from a catalogue);
//! lines starting with "#" are ignored.
//! `VELDRA_DIAG_META=noms.tsv cargo test -p veldrad meta::live_diag -- --ignored --nocapture`

use std::collections::BTreeMap;

use veldra_core::listing::Category;

use super::sources::Sources;
use super::{games::Igdb, Client};

#[derive(Default)]
struct Count {
    total: usize,
    image_before: usize,
    desc_before: usize,
    found: usize,
    image_after: usize,
    desc_after: usize,
    moved: usize,
    errors: usize,
}

#[test]
#[ignore]
fn online_diagnostic() {
    let Ok(path) = std::env::var("VELDRA_DIAG_META") else {
        eprintln!("VELDRA_DIAG_META missing");
        return;
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let text = std::fs::read_to_string(path).unwrap();
    let client = Client::new().unwrap();
    let igdb = rt.block_on(Igdb::from_keychain(&client));
    let mut sources = rt.block_on(Sources::new(&client, igdb.as_ref()));
    let mut counts: BTreeMap<String, Count> = BTreeMap::new();
    let started = std::time::Instant::now();
    for line in text
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
    {
        let cols: Vec<&str> = line.split('\t').collect();
        let [cat, image, desc, raw] = cols[..] else {
            continue;
        };
        let Some(category) = Category::parse(cat) else {
            continue;
        };
        let c = counts.entry(cat.to_owned()).or_default();
        c.total += 1;
        let had_image = image == "1";
        let had_desc = desc == "1";
        c.image_before += usize::from(had_image);
        c.desc_before += usize::from(had_desc);
        let found = match rt.block_on(sources.lookup(category, raw)) {
            Ok(found) => found,
            Err(e) => {
                c.errors += 1;
                eprintln!("ERROR  {cat}  {raw}  ({e:#})");
                continue;
            }
        };
        let mut image_ok = had_image;
        if !had_image {
            for url in found.infos.iter().filter_map(|i| i.image_url.as_deref()) {
                if rt.block_on(client.image(url)).is_some() {
                    image_ok = true;
                    break;
                }
            }
        }
        let desc_ok = had_desc || found.infos.iter().any(|i| !i.overview.trim().is_empty());
        if !found.infos.is_empty() {
            c.found += 1;
        }
        c.image_after += usize::from(image_ok);
        c.desc_after += usize::from(desc_ok);
        c.moved += usize::from(found.move_to.is_some());
        let names: Vec<String> = found
            .infos
            .iter()
            .map(|i| format!("{}:{}", i.id.0, i.title))
            .collect();
        eprintln!(
            "{}  {cat}  {raw}  =>  {}{}",
            if found.infos.is_empty() {
                "RIEN  "
            } else {
                "FOUND "
            },
            names.join(" | "),
            found
                .move_to
                .map(|c| format!("  [sorted into {}]", c.as_str()))
                .unwrap_or_default()
        );
    }
    eprintln!("\n## Summary ({} s)", started.elapsed().as_secs());
    eprintln!(
        "category\tnames\tfound\timage before→after\tsummary before→after\tsorted elsewhere\terrors"
    );
    for (cat, c) in counts {
        eprintln!(
            "{cat}\t{}\t{}\t{}→{}\t{}→{}\t{}\t{}",
            c.total,
            c.found,
            c.image_before,
            c.image_after,
            c.desc_before,
            c.desc_after,
            c.moved,
            c.errors
        );
    }
}
