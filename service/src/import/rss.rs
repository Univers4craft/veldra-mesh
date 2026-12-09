//! Flux RSS (ou Atom) de torrents ajoutés par l'utilisateur, comme dans
//! n'importe quel client torrent. Pour chaque article, le lien est trouvé
//! dans cet ordre : lien magnet, empreinte (`torrent:infoHash`), puis fichier
//! .torrent, téléchargé et lu pour en tirer l'empreinte et la taille.
//!
//! Ces fiches restent sur ce PC : elles ne sont jamais transmises aux pairs.

use std::collections::BTreeMap;
use std::sync::Arc;

use librqbit::Magnet;
use tokio::sync::Semaphore;
use veldra_core::listing::{Category, ListingBody, FORMAT_VERSION, MAX_DESCRIPTION};

use super::text::{clean_html, clip, decode_entities, now};
use super::{is_btih, magnet};

const MAX_FEED_BYTES: usize = 5 * 1024 * 1024;
const MAX_TORRENT_BYTES: usize = 4 * 1024 * 1024;
const MAX_ITEMS: usize = 150;

pub struct Feed {
    pub url: String,
    pub name: String,
    pub category: Category,
    /// Adresse qui peut venir d'un autre utilisateur (domaine public en
    /// https) : lue avec `safe_http`, et les .torrent qu'elle cite aussi.
    pub guarded: bool,
}

/// Ce qu'un article dit de son contenu, avant de chercher l'empreinte.
#[derive(Debug, Default, PartialEq)]
struct Item {
    title: String,
    description: String,
    size: u64,
    magnet: Option<String>,
    info_hash: Option<String>,
    torrent_url: Option<String>,
    /// Torrent marqué privé (tracker privé) : jamais transmis aux pairs.
    private: bool,
}

pub async fn fetch(
    client: &reqwest::Client,
    feed: &Feed,
    publisher: &str,
    limit: &Arc<Semaphore>,
) -> anyhow::Result<Vec<ListingBody>> {
    let guarded = feed.guarded;
    let raw = read_limited(client, &feed.url, MAX_FEED_BYTES, guarded)
        .await
        .map_err(|e| anyhow::anyhow!("{} : {e:#}", feed.name))?;
    let xml = String::from_utf8_lossy(&raw);
    let items = parse(&xml).map_err(|e| anyhow::anyhow!("{} : flux illisible ({e})", feed.name))?;

    let mut tasks = tokio::task::JoinSet::new();
    for item in items {
        let (client, limit) = (client.clone(), limit.clone());
        tasks.spawn(async move {
            let _permit = limit.acquire().await;
            resolve(&client, item, guarded).await
        });
    }
    let total = tasks.len();
    let mut bodies = Vec::new();
    while let Some(done) = tasks.join_next().await {
        if let Ok(Some((item, hash, link))) = done {
            bodies.push(body(feed, publisher, item, &hash, link));
        }
    }
    // Flux d'annonces (liens vers des pages web) : le dire plutôt que rien.
    if total > 0 && bodies.is_empty() {
        anyhow::bail!(
            "aucun torrent dans ce flux ({total} articles ignorés) : il faut un flux dont les articles ont un lien magnet ou un fichier .torrent"
        );
    }
    Ok(bodies)
}

/// Trouve l'empreinte et le lien magnet d'un article.
async fn resolve(
    client: &reqwest::Client,
    mut item: Item,
    guarded: bool,
) -> Option<(Item, String, String)> {
    if let Some(m) = item.magnet.take() {
        let parsed = Magnet::parse(&m).ok()?;
        let hash = parsed.as_id20()?.as_string();
        let link = magnet(&hash, &item.title, &parsed.trackers, None);
        return Some((item, hash, link));
    }
    if let Some(hash) = item.info_hash.take().filter(|h| is_btih(h)) {
        let link = magnet(&hash, &item.title, &[], item.torrent_url.as_deref());
        return Some((item, hash.to_lowercase(), link));
    }
    let url = item.torrent_url.clone()?;
    let raw = read_limited(client, &url, MAX_TORRENT_BYTES, guarded)
        .await
        .ok()?;
    let meta = librqbit::torrent_from_bytes(&raw).ok()?;
    let hash = meta.info_hash.as_string();
    let trackers: Vec<String> = meta
        .iter_announce()
        .filter_map(|t| std::str::from_utf8(t.as_ref()).ok().map(str::to_owned))
        .collect();
    if item.size == 0 {
        item.size = total_length(&meta.info.data);
    }
    item.private = meta.info.data.private;
    let link = magnet(&hash, &item.title, &trackers, Some(&url));
    Some((item, hash, link))
}

/// Taille totale d'un torrent (fichier unique ou liste de fichiers).
pub fn total_length<B>(info: &librqbit::TorrentMetaV1Info<B>) -> u64 {
    info.length
        .or_else(|| {
            info.files
                .as_ref()
                .map(|f| f.iter().map(|f| f.length).sum())
        })
        .unwrap_or(0)
}

fn body(feed: &Feed, publisher: &str, item: Item, hash: &str, link: String) -> ListingBody {
    ListingBody {
        version: FORMAT_VERSION,
        category: feed.category,
        title: clip(&item.title, 200),
        year: None,
        description: clip(&clean_html(&item.description), MAX_DESCRIPTION.min(2_000)),
        tags: if item.private {
            vec!["rss".into(), super::PRIVATE_TAG.into()]
        } else {
            vec!["rss".into()]
        },
        details: BTreeMap::new(),
        external_ids: BTreeMap::from([("rss".to_owned(), hash.to_owned())]),
        size_bytes: item.size,
        magnet: Some(link),
        image_hex: None,
        licence: "Non précisée (source personnelle)".into(),
        publisher: publisher.to_owned(),
        publisher_name: clip(&feed.name, 60),
        published_at: now(),
    }
}

async fn read_limited(
    client: &reqwest::Client,
    url: &str,
    max: usize,
    guarded: bool,
) -> anyhow::Result<Vec<u8>> {
    let parsed = reqwest::Url::parse(url)?;
    anyhow::ensure!(
        !guarded || crate::safe_http::url_allowed(&parsed),
        "adresse locale refusée"
    );
    let mut resp = client.get(parsed).send().await?.error_for_status()?;
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        out.extend_from_slice(&chunk);
        anyhow::ensure!(out.len() <= max, "réponse trop lourde");
    }
    Ok(out)
}

fn parse(xml: &str) -> Result<Vec<Item>, roxmltree::Error> {
    let doc = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            ..Default::default()
        },
    )?;
    let items = doc
        .descendants()
        .filter(|n| matches!(n.tag_name().name(), "item" | "entry"))
        .take(MAX_ITEMS)
        .filter_map(|n| item(&n))
        .collect();
    Ok(items)
}

fn item(node: &roxmltree::Node) -> Option<Item> {
    let mut it = Item::default();
    let mut links: Vec<String> = Vec::new();
    for child in node.children().filter(|c| c.is_element()) {
        let value = child
            .text()
            .map(|t| decode_entities(t.trim()))
            .unwrap_or_default();
        match child.tag_name().name() {
            "title" => it.title = value,
            "description" | "summary" | "content" => it.description = value,
            "infoHash" => it.info_hash = Some(value),
            "magnetURI" => links.insert(0, value),
            "contentLength" | "size" => it.size = value.parse().unwrap_or(it.size),
            "link" | "guid" => {
                links.push(child.attribute("href").map(str::to_owned).unwrap_or(value))
            }
            "enclosure" => {
                if let Some(len) = child.attribute("length").and_then(|l| l.parse().ok()) {
                    it.size = it.size.max(len);
                }
                if let Some(url) = child.attribute("url") {
                    links.insert(0, url.to_owned());
                }
            }
            _ => {}
        }
    }
    it.title = it.title.trim().to_owned();
    if it.title.is_empty() {
        return None;
    }
    it.magnet = links.iter().find(|l| l.starts_with("magnet:?")).cloned();
    it.torrent_url = links
        .iter()
        .find(|l| (l.starts_with("https://") || l.starts_with("http://")) && is_torrent_link(l))
        .cloned();
    Some(it)
}

fn is_torrent_link(url: &str) -> bool {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_lowercase();
    path.ends_with(".torrent") || path.contains("/download/")
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0"?>
<rss version="2.0" xmlns:torrent="http://xmlns.ezrss.it/0.1/">
  <channel><title>Exemple</title>
    <item>
      <title>Film libre</title>
      <link>https://exemple.org/films/1</link>
      <enclosure url="https://exemple.org/download/1.torrent" length="1234" type="application/x-bittorrent"/>
      <description>&lt;p&gt;Un film&lt;/p&gt;</description>
    </item>
    <item>
      <title>Concert</title>
      <torrent:infoHash>ABCDEF0123456789ABCDEF0123456789ABCDEF01</torrent:infoHash>
      <torrent:contentLength>5000</torrent:contentLength>
    </item>
    <item>
      <title>Livre</title>
      <link>magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef02&amp;dn=Livre</link>
    </item>
    <item><description>sans titre</description></item>
  </channel>
</rss>"#;

    #[test]
    fn lit_les_articles_d_un_flux() {
        let items = parse(FEED).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(
            items[0].torrent_url.as_deref(),
            Some("https://exemple.org/download/1.torrent")
        );
        assert_eq!(items[0].size, 1234);
        assert_eq!(
            items[1].info_hash.as_deref(),
            Some("ABCDEF0123456789ABCDEF0123456789ABCDEF01")
        );
        assert_eq!(items[1].size, 5000);
        assert!(items[2].magnet.as_deref().unwrap().contains("dn=Livre"));
    }

    #[test]
    fn refuse_les_dtd() {
        let evil = r#"<?xml version="1.0"?><!DOCTYPE x [<!ENTITY a "aaaa">]><rss><item><title>&a;</title></item></rss>"#;
        assert!(parse(evil).is_err());
    }

    #[test]
    fn fingerprint_and_magnet_without_download() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let client = reqwest::Client::new();
        let mut items = parse(FEED).unwrap();
        let (_, hash, link) = rt
            .block_on(resolve(&client, items.remove(2), false))
            .unwrap();
        assert_eq!(hash, "abcdef0123456789abcdef0123456789abcdef02");
        assert!(link
            .starts_with("magnet:?xt=urn:btih:abcdef0123456789abcdef0123456789abcdef02&dn=Livre"));
        let (_, hash, _) = rt
            .block_on(resolve(&client, items.remove(1), false))
            .unwrap();
        assert_eq!(hash, "abcdef0123456789abcdef0123456789abcdef01");
    }
}
