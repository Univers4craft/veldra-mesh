//! Réponses Torznab : capacités (`t=caps`), résultats (flux RSS) et erreurs.

use std::fmt::Write;

use super::search::{torznab_category, Found, DEFAULT_LIMIT, MAX_LIMIT};
use crate::catalogue::TorznabRow;

pub const XML: &str = "application/xml; charset=utf-8";
pub const RSS: &str = "application/rss+xml; charset=utf-8";
const HEAD: &str = r#"<?xml version="1.0" encoding="UTF-8"?>"#;

/// Sous-catégorie annoncée : numéro et nom.
type Sub = (u32, &'static str);

/// Catégories annoncées (numéros standard de Newznab/Torznab).
const CATEGORIES: [(u32, &str, &[Sub]); 7] = [
    (2000, "Movies", &[]),
    (5000, "TV", &[]),
    (3000, "Audio", &[]),
    (7000, "Books", &[(7010, "Books/Mags")]),
    (4000, "PC", &[(4050, "PC/Games")]),
    (1000, "Console", &[]),
    (8000, "Other", &[]),
];

pub fn caps() -> String {
    let mut out = String::from(HEAD);
    out.push_str(
        r#"<caps><server version="1.0" title="Veldra Mesh" strapline="Catalogue pair à pair"/>"#,
    );
    let _ = write!(
        out,
        r#"<limits max="{MAX_LIMIT}" default="{DEFAULT_LIMIT}"/>"#
    );
    out.push_str(concat!(
        "<searching>",
        r#"<search available="yes" supportedParams="q"/>"#,
        r#"<tv-search available="yes" supportedParams="q,season,ep,tmdbid"/>"#,
        r#"<movie-search available="yes" supportedParams="q,tmdbid"/>"#,
        r#"<music-search available="yes" supportedParams="q"/>"#,
        r#"<audio-search available="yes" supportedParams="q"/>"#,
        r#"<book-search available="yes" supportedParams="q"/>"#,
        "</searching><categories>",
    ));
    for (id, name, subs) in &CATEGORIES {
        let _ = write!(out, r#"<category id="{id}" name="{name}">"#);
        for (sub, sub_name) in *subs {
            let _ = write!(out, r#"<subcat id="{sub}" name="{sub_name}"/>"#);
        }
        out.push_str("</category>");
    }
    out.push_str("</categories></caps>");
    out
}

pub fn error(code: u16, description: &str) -> String {
    format!(
        r#"{HEAD}<error code="{code}" description="{}"/>"#,
        escape(description)
    )
}

pub fn results(found: &Found, offset: u32) -> String {
    let mut out = String::from(HEAD);
    out.push_str(concat!(
        r#"<rss version="2.0" xmlns:atom="http://www.w3.org/2005/Atom" "#,
        r#"xmlns:torznab="http://torznab.com/schemas/2015/feed"><channel>"#,
        "<title>Veldra Mesh</title>",
        "<description>Catalogue de Veldra Mesh</description>",
        "<link>https://github.com/veldra-opensource/veldra-mesh</link>",
    ));
    let _ = write!(
        out,
        r#"<torznab:response offset="{offset}" total="{}"/>"#,
        found.total
    );
    for row in &found.rows {
        item(&mut out, row);
    }
    out.push_str("</channel></rss>");
    out
}

fn item(out: &mut String, row: &TorznabRow) {
    let title = match (&row.torrent, row.year) {
        (Some(name), _) if !name.trim().is_empty() => name.clone(),
        (_, Some(year)) => format!("{} ({year})", row.title),
        _ => row.title.clone(),
    };
    let magnet = escape(&row.magnet);
    let category = torznab_category(&row.category);
    let _ = write!(
        out,
        concat!(
            "<item><title>{title}</title>",
            r#"<guid isPermaLink="false">veldra:{id}</guid>"#,
            "<link>{magnet}</link>",
            "<pubDate>{date}</pubDate>",
            "<size>{size}</size>",
            "<category>{category}</category>",
            r#"<enclosure url="{magnet}" length="{size}" type="application/x-bittorrent;x-scheme-handler/magnet"/>"#,
            r#"<torznab:attr name="category" value="{category}"/>"#,
            r#"<torznab:attr name="size" value="{size}"/>"#,
            r#"<torznab:attr name="infohash" value="{hash}"/>"#,
            r#"<torznab:attr name="magneturl" value="{magnet}"/>"#,
        ),
        title = escape(&title),
        id = escape(&row.id),
        magnet = magnet,
        date = rfc2822(row.published_at),
        size = row.size_bytes,
        category = category,
        hash = escape(&row.hash),
    );
    if let Some(peers) = row.peers {
        // Le DHT ne dit pas qui a le fichier complet : toutes les sources
        // vues comptent comme partageurs.
        let _ = write!(
            out,
            r#"<torznab:attr name="seeders" value="{peers}"/><torznab:attr name="peers" value="{peers}"/>"#
        );
    }
    if let Some(tmdb) = row.tmdb {
        let _ = write!(out, r#"<torznab:attr name="tmdbid" value="{tmdb}"/>"#);
    }
    if let Some(year) = row.year {
        let _ = write!(out, r#"<torznab:attr name="year" value="{year}"/>"#);
    }
    out.push_str("</item>");
}

/// Date au format des flux RSS (« Sun, 06 Dec 2026 17:52:39 +0000 »).
pub fn rfc2822(secs: u64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let days = (secs / 86_400) as i64;
    let rest = secs % 86_400;
    let (y, m, d) = crate::rendezvous::civil_from_days(days);
    format!(
        "{}, {d:02} {} {y:04} {:02}:{:02}:{:02} +0000",
        DAYS[(days % 7) as usize],
        MONTHS[(m - 1) as usize],
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

/// Texte sûr dans un élément ou un attribut XML. Les caractères de
/// contrôle (interdits en XML 1.0) sont retirés.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row() -> TorznabRow {
        TorznabRow {
            id: "abc".into(),
            category: "serie".into(),
            title: "Show".into(),
            year: Some(2020),
            torrent: Some("Show.S01E02.1080p.WEB <x> & co".into()),
            size_bytes: 1234,
            published_at: 1_796_579_559,
            magnet:
                "magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567&dn=a&tr=udp://t:1"
                    .into(),
            hash: "0123456789abcdef0123456789abcdef01234567".into(),
            peers: Some(7),
            tmdb: Some(1403),
        }
    }

    #[test]
    fn date_rss() {
        assert_eq!(rfc2822(0), "Thu, 01 Jan 1970 00:00:00 +0000");
        assert_eq!(rfc2822(1_796_579_559), "Sun, 06 Dec 2026 17:52:39 +0000");
    }

    #[test]
    fn resultats_bien_formes() {
        let found = Found {
            rows: vec![row()],
            total: 1,
        };
        let xml = results(&found, 0);
        let doc = roxmltree::Document::parse(&xml).expect("XML valide");
        let item = doc.descendants().find(|n| n.has_tag_name("item")).unwrap();
        let text = |tag: &str| {
            item.children()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .unwrap()
                .to_owned()
        };
        assert_eq!(text("title"), "Show.S01E02.1080p.WEB <x> & co");
        assert!(text("link").contains("&tr=udp"));
        assert_eq!(text("category"), "5000");
        let attr = |name: &str| {
            item.children()
                .find(|n| n.has_tag_name("attr") && n.attribute("name") == Some(name))
                .and_then(|n| n.attribute("value"))
                .map(str::to_owned)
        };
        assert_eq!(attr("seeders").as_deref(), Some("7"));
        assert_eq!(attr("tmdbid").as_deref(), Some("1403"));
        assert_eq!(
            attr("infohash").as_deref(),
            Some("0123456789abcdef0123456789abcdef01234567")
        );
    }

    #[test]
    fn caps_et_erreur_bien_formes() {
        let caps = caps();
        let doc = roxmltree::Document::parse(&caps).unwrap();
        assert!(doc.descendants().any(|n| n.has_tag_name("tv-search")));
        assert!(caps.contains(r#"<subcat id="4050""#));
        let err = error(100, "Clé \"fausse\" <x>");
        let doc = roxmltree::Document::parse(&err).unwrap();
        assert_eq!(
            doc.root_element().attribute("description"),
            Some("Clé \"fausse\" <x>")
        );
    }
}
