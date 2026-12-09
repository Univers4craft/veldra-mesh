//! Logiciels absents de Wikidata (outils commerciaux surtout) : catalogues
//! de paquets publics, sans clé.
//! - Chocolatey (Windows) : nom officiel, résumé, éditeur, icône, site ;
//! - Flathub (Linux) : nom, résumé, développeur, icône.

use serde_json::{json, Value};

use super::pace::Pace;
use super::{similarity, Client, Info};

const CHOCOLATEY: &str = "https://community.chocolatey.org/api/v2/Search()";
const FLATHUB: &str = "https://flathub.org/api/v2/search";
pub static CHOCO_PACE: Pace = Pace::new(1000);
pub static FLATHUB_PACE: Pace = Pace::new(300);

/// Ressemblance exigée : les noms de paquets sont courts et proches les
/// uns des autres (« ccleaner », « ccleaner-browser »).
const CLOSE: f64 = 0.8;

pub async fn chocolatey(client: &Client, names: &[String]) -> anyhow::Result<Option<Info>> {
    for name in names.iter().take(2) {
        if !CHOCO_PACE.open() {
            return Ok(None);
        }
        let term = format!("'{}'", name.replace('\'', " "));
        CHOCO_PACE.wait().await;
        let request = client.http.get(CHOCOLATEY).query(&[
            ("$filter", "IsLatestVersion"),
            ("searchTerm", term.as_str()),
            ("targetFramework", "''"),
            ("includePrerelease", "false"),
            ("$top", "10"),
        ]);
        let text = client.text(request).await;
        let text = CHOCO_PACE.record(text)?;
        if let Some(found) = best_package(&text, name) {
            return Ok(Some(found));
        }
    }
    Ok(None)
}

fn best_package(xml: &str, name: &str) -> Option<Info> {
    let doc = roxmltree::Document::parse(xml).ok()?;
    doc.descendants()
        .filter(|n| n.tag_name().name() == "entry")
        .find_map(|entry| {
            let field = |tag: &str| {
                entry
                    .descendants()
                    .find(|n| n.tag_name().name() == tag)
                    .and_then(|n| n.text())
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
            };
            // Identifiant du paquet : <title> du flux (« revo-uninstaller »).
            let id = field("title").or_else(|| field("Id"))?;
            let title = field("Title").unwrap_or(id);
            // Paquet abandonné (« [Deprecated] Minecraft Launcher »).
            if title.starts_with('[') {
                return None;
            }
            let bare = package_title(title);
            let close = similarity(name, &bare).max(similarity(name, &id.replace('-', " ")));
            if close < CLOSE {
                return None;
            }
            let author = entry
                .descendants()
                .find(|n| n.tag_name().name() == "author")
                .and_then(|a| a.descendants().find(|n| n.tag_name().name() == "name"))
                .and_then(|n| n.text())
                .or_else(|| field("Authors"));
            // Le résumé court : la description est souvent du Markdown
            // de paquetage (liens choco://, notes).
            let overview = field("summary")
                .or_else(|| field("Summary"))
                .unwrap_or_default();
            Some(Info {
                id: ("chocolatey", id.to_owned()),
                title: bare,
                overview: overview.to_owned(),
                year: None,
                genres: Vec::new(),
                creator: author.map(|a| ("editeur", a.trim().to_owned())),
                image_url: field("IconUrl")
                    .filter(|u| u.starts_with("https://"))
                    .map(str::to_owned),
            })
        })
}

/// « Revo Uninstaller Free (Install) » → « Revo Uninstaller ».
fn package_title(title: &str) -> String {
    let head = title.split(" (").next().unwrap_or(title);
    head.split_whitespace()
        .filter(|w| !matches!(w.to_lowercase().as_str(), "free" | "portable" | "install"))
        .collect::<Vec<_>>()
        .join(" ")
}

pub async fn flathub(client: &Client, names: &[String]) -> anyhow::Result<Option<Info>> {
    let Some(name) = names.first() else {
        return Ok(None);
    };
    if !FLATHUB_PACE.open() {
        return Ok(None);
    }
    FLATHUB_PACE.wait().await;
    let json = FLATHUB_PACE.record(
        client
            .json(client.http.post(FLATHUB).json(&json!({ "query": name })))
            .await,
    )?;
    Ok(best_app(&json, name))
}

fn best_app(json: &Value, name: &str) -> Option<Info> {
    let hits = json["hits"].as_array().or_else(|| json.as_array())?;
    hits.iter().find_map(|h| {
        let title = h["name"].as_str()?;
        if similarity(name, title) < CLOSE {
            return None;
        }
        Some(Info {
            id: ("flathub", h["app_id"].as_str()?.to_owned()),
            title: title.to_owned(),
            overview: h["summary"].as_str().unwrap_or_default().to_owned(),
            creator: h["developer_name"]
                .as_str()
                .map(|d| ("editeur", d.to_owned())),
            image_url: h["icon"]
                .as_str()
                .filter(|u| u.starts_with("https://"))
                .map(str::to_owned),
            ..Info::default()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:d="http://schemas.microsoft.com/ado/2007/08/dataservices" xmlns:m="http://schemas.microsoft.com/ado/2007/08/dataservices/metadata">
 <entry>
  <title type="text">ccleaner-browser</title><author><name>Piriform</name></author>
  <m:properties><d:Id>ccleaner-browser</d:Id><d:Title>CCleaner Browser</d:Title></m:properties>
 </entry>
 <entry>
  <title type="text">ccleaner</title><summary type="text">Optimization and cleaning utility for Windows</summary>
  <author><name>Piriform</name></author>
  <m:properties>
   <d:Id>ccleaner</d:Id><d:Title>CCleaner</d:Title>
   <d:IconUrl>https://cdn.jsdelivr.net/gh/x/ccleaner.png</d:IconUrl>
  </m:properties>
 </entry>
</feed>"#;

    #[test]
    fn chocolatey_package() {
        let info = best_package(FEED, "CCleaner").unwrap();
        assert_eq!(info.id, ("chocolatey", "ccleaner".into()));
        assert_eq!(
            info.overview,
            "Optimization and cleaning utility for Windows"
        );
        assert_eq!(info.creator, Some(("editeur", "Piriform".into())));
        assert!(best_package(FEED, "Revo Uninstaller").is_none());
    }

    #[test]
    fn appli_flathub() {
        let json: Value = serde_json::from_str(
            r#"{"hits":[{"name":"VLC","app_id":"org.videolan.VLC","summary":"Lecteur",
                "developer_name":"VideoLAN","icon":"https://dl.flathub.org/vlc.png"}]}"#,
        )
        .unwrap();
        assert_eq!(best_app(&json, "VLC").unwrap().id.1, "org.videolan.VLC");
        assert!(best_app(&json, "GIMP").is_none());
        assert_eq!(
            package_title("Revo Uninstaller Free (Install)"),
            "Revo Uninstaller"
        );
    }
}
