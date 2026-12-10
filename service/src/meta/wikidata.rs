//! Wikidata (no key), shared by software, press and books:
//! we search the name, re-read in ONE request all the nearby entities
//! found, and keep the first one that is really of the wanted kind, based on
//! its nature (P31), its properties or, failing that, its description. The summary
//! comes from Wikipedia (in French, otherwise in English).

use serde_json::Value;

use super::pace::Pace;
use super::{similarity, Client, Info};

const API: &str = "https://www.wikidata.org/w/api.php";
const FILE: &str = "https://commons.wikimedia.org/wiki/Special:FilePath/";
/// Wikidata refuses (429) bursts: 3 requests per second at most.
pub static PACE: Pace = Pace::new(330);

/// What we search for on Wikidata.
pub struct Kind {
    pub source: &'static str,
    /// Accepted natures (P31).
    pub classes: &'static [&'static str],
    /// Rejected natures (P31) even if the rest fits (video games for
    /// software).
    pub reject: &'static [&'static str],
    /// Properties that are enough to say it is the right kind.
    pub props: &'static [&'static str],
    /// Description words that say it too.
    pub words: &'static [&'static str],
    /// Property of the creator (developer, publisher, author) and its role.
    pub creator: (&'static str, &'static str),
    /// Minimum similarity between the searched name and the label.
    pub min_similarity: f64,
}

pub async fn find(
    client: &Client,
    candidates: &[String],
    kind: &Kind,
) -> anyhow::Result<Option<Info>> {
    for candidate in candidates {
        let hits = search(client, candidate, kind).await?;
        if hits.is_empty() {
            continue;
        }
        let ids = hits.join("|");
        let entities = get(
            client,
            &[
                ("action", "wbgetentities"),
                ("ids", ids.as_str()),
                ("props", "labels|descriptions|claims|sitelinks"),
                ("languages", "fr|en|mul"),
                ("sitefilter", "frwiki|enwiki"),
                ("format", "json"),
            ],
        )
        .await?;
        let Some((id, e)) = hits.iter().find_map(|id| {
            Some((id, &entities["entities"][id.as_str()])).filter(|(_, e)| fits(e, kind))
        }) else {
            continue;
        };
        let mut info = describe(client, id, e, kind).await;
        // Label only in other languages: the searched name.
        if info.title.trim().is_empty() {
            info.title = candidate.clone();
        }
        return Ok(Some(info));
    }
    Ok(None)
}

/// Identifiers of the results whose name or an alias is similar enough.
async fn search(client: &Client, name: &str, kind: &Kind) -> anyhow::Result<Vec<String>> {
    let found = get(
        client,
        &[
            ("action", "wbsearchentities"),
            ("search", name),
            ("language", "fr"),
            ("uselang", "fr"),
            ("type", "item"),
            ("limit", "10"),
            ("format", "json"),
        ],
    )
    .await?;
    Ok(close_hits(&found, name, kind.min_similarity))
}

fn close_hits(found: &Value, name: &str, min: f64) -> Vec<String> {
    found["search"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| {
            let label = r["label"].as_str().unwrap_or_default();
            let alias = r["match"]["text"].as_str().unwrap_or_default();
            similarity(name, label).max(similarity(name, alias)) >= min
        })
        .filter_map(|r| r["id"].as_str().map(str::to_owned))
        .take(7)
        .collect()
}

/// The entity is of the wanted kind.
fn fits(e: &Value, kind: &Kind) -> bool {
    let natures: Vec<&str> = e["claims"]["P31"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| c["mainsnak"]["datavalue"]["value"]["id"].as_str())
        .collect();
    if natures.iter().any(|q| kind.reject.contains(q)) {
        return false;
    }
    let by_class = natures.iter().any(|q| kind.classes.contains(q));
    let by_prop = kind.props.iter().any(|p| e["claims"][*p].is_array());
    let desc = ["fr", "en"]
        .iter()
        .filter_map(|l| e["descriptions"][*l]["value"].as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let by_words = kind.words.iter().any(|w| desc.contains(w));
    by_class || by_prop || by_words
}

async fn describe(client: &Client, id: &str, e: &Value, kind: &Kind) -> Info {
    let label = text_in(&e["labels"]).unwrap_or_default();
    let image = claim_string(e, "P154")
        .or_else(|| claim_string(e, "P18"))
        .map(|file| image_url(&file));
    let year = ["P577", "P571"].iter().find_map(|p| claim_year(e, p));
    let creator = match claim_item(e, kind.creator.0) {
        Some(q) => get(
            client,
            &[
                ("action", "wbgetentities"),
                ("ids", q.as_str()),
                ("props", "labels"),
                ("languages", "fr|en|mul"),
                ("format", "json"),
            ],
        )
        .await
        .ok()
        .and_then(|d| text_in(&d["entities"][q.as_str()]["labels"])),
        None => None,
    };
    let mut overview = summary(client, e).await;
    if overview.is_empty() {
        overview = text_in(&e["descriptions"]).unwrap_or_default();
    }
    Info {
        id: (kind.source, id.to_owned()),
        title: label,
        overview,
        year,
        genres: Vec::new(),
        creator: creator.map(|c| (kind.creator.1, c)),
        image_url: image,
    }
}

/// Summary of the linked Wikipedia article, in French otherwise in English.
async fn summary(client: &Client, e: &Value) -> String {
    for (site, host) in [("frwiki", "fr"), ("enwiki", "en")] {
        let Some(title) = e["sitelinks"][site]["title"].as_str() else {
            continue;
        };
        let mut url = url::Url::parse(&format!(
            "https://{host}.wikipedia.org/api/rest_v1/page/summary/"
        ))
        .expect("valid address");
        url.path_segments_mut()
            .expect("base address")
            .pop_if_empty()
            .push(&title.replace(' ', "_"));
        PACE.wait().await;
        if let Ok(s) = client.json(client.http.get(url.as_str())).await {
            let text = s["extract"].as_str().unwrap_or_default();
            if !text.is_empty() {
                return text.to_owned();
            }
        }
    }
    String::new()
}

async fn get(client: &Client, query: &[(&str, &str)]) -> anyhow::Result<Value> {
    if !PACE.open() {
        anyhow::bail!("Wikidata en pause (trop de refus)");
    }
    PACE.wait().await;
    PACE.record(client.json(client.http.get(API).query(query)).await)
}

fn text_in(map: &Value) -> Option<String> {
    // "mul": label common to all languages (proper names).
    ["fr", "en", "mul"]
        .iter()
        .find_map(|l| map[*l]["value"].as_str().map(str::to_owned))
}

fn claim_string(e: &Value, prop: &str) -> Option<String> {
    e["claims"][prop][0]["mainsnak"]["datavalue"]["value"]
        .as_str()
        .map(str::to_owned)
}

fn claim_item(e: &Value, prop: &str) -> Option<String> {
    e["claims"][prop][0]["mainsnak"]["datavalue"]["value"]["id"]
        .as_str()
        .filter(|id| id.starts_with('Q') && id[1..].bytes().all(|b| b.is_ascii_digit()))
        .map(str::to_owned)
}

/// "+2001-02-01T00:00:00Z" → 2001.
fn claim_year(e: &Value, prop: &str) -> Option<u16> {
    let time = e["claims"][prop][0]["mainsnak"]["datavalue"]["value"]["time"].as_str()?;
    time.trim_start_matches('+').get(..4)?.parse().ok()
}

/// 400 px PNG thumbnail (logos are often SVG).
fn image_url(file: &str) -> String {
    let mut url = url::Url::parse(FILE).expect("valid address");
    url.path_segments_mut()
        .expect("base address")
        .pop_if_empty()
        .push(&file.replace(' ', "_"));
    url.query_pairs_mut().append_pair("width", "400");
    url.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const SOFT: Kind = Kind {
        source: "wikidata",
        classes: &["Q7397"],
        reject: &["Q7889"],
        props: &["P348"],
        words: &["logiciel"],
        creator: ("P178", "editeur"),
        min_similarity: 0.75,
    };

    #[test]
    fn genre_by_nature_property_or_description() {
        let by_class = json!({ "claims": { "P31": [{ "mainsnak": { "datavalue": { "value": { "id": "Q7397" } } } }] } });
        let by_prop = json!({ "claims": { "P348": [{}] } });
        let by_words = json!({ "descriptions": { "fr": { "value": "Logiciel de retouche" } } });
        let blender = json!({ "descriptions": { "fr": { "value": "mixeur de cuisine" } } });
        assert!(fits(&by_class, &SOFT));
        assert!(fits(&by_prop, &SOFT));
        assert!(fits(&by_words, &SOFT));
        assert!(!fits(&blender, &SOFT));
        let game = json!({ "claims": { "P31": [{ "mainsnak": { "datavalue": { "value": { "id": "Q7889" } } } }], "P348": [{}] } });
        assert!(!fits(&game, &SOFT));
    }

    #[test]
    fn close_results() {
        let found = json!({ "search": [
            { "id": "Q1", "label": "Blender", "match": { "text": "Blender" } },
            { "id": "Q2", "label": "Blender Foundation" },
            { "id": "Q3", "label": "Microsoft Windows", "match": { "text": "Windows" } },
        ]});
        assert_eq!(close_hits(&found, "Blender", 0.75), ["Q1"]);
        assert_eq!(close_hits(&found, "Windows", 0.75), ["Q3"]);
    }

    #[test]
    fn year_and_image() {
        let e = json!({ "claims": {
            "P571": [{ "mainsnak": { "datavalue": { "value": { "time": "+1995-01-02T00:00:00Z" } } } }],
            "P154": [{ "mainsnak": { "datavalue": { "value": "Blender logo no text.svg" } } }],
        }});
        assert_eq!(claim_year(&e, "P571"), Some(1995));
        assert_eq!(
            image_url(&claim_string(&e, "P154").unwrap()),
            "https://commons.wikimedia.org/wiki/Special:FilePath/Blender_logo_no_text.svg?width=400"
        );
    }
}
