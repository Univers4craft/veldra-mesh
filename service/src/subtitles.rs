//! Sous-titres de la visionneuse, cherchés sur OpenSubtitles.com avec la
//! clé personnelle de l'utilisateur (Réglages › Clés d'API). Seuls le titre
//! cherché et la langue partent, vers OpenSubtitles et lui seul ; le fichier
//! revient en texte à l'interface, qui l'affiche sans jamais l'exécuter.
//!
//! Les sous-titres trouvés dans le torrent lui-même ou choisis sur le disque
//! ne passent pas par ici : l'interface les lit directement.

use std::time::Duration;

use anyhow::{anyhow, bail, Context};
use serde::Serialize;
use serde_json::Value;
use veldra_core::keychain::Keychain;
use veldra_core::secrets::ApiKey;

const API: &str = "https://api.opensubtitles.com/api/v1";
const WAIT: Duration = Duration::from_secs(15);
/// Un fichier de sous-titres dépasse rarement 200 ko.
const MAX_FILE: usize = 2 * 1024 * 1024;
const MAX_RESULTS: usize = 40;

#[derive(Debug, Serialize, PartialEq)]
pub struct Found {
    pub file_id: u64,
    pub name: String,
    pub language: String,
    pub downloads: u64,
    pub hearing_impaired: bool,
}

#[derive(Debug, Serialize)]
pub struct Downloaded {
    pub name: String,
    pub text: String,
    /// Téléchargements encore permis aujourd'hui par OpenSubtitles.
    pub remaining: Option<i64>,
}

async fn key() -> anyhow::Result<String> {
    tokio::task::spawn_blocking(|| ApiKey::OpenSubtitles.get(&Keychain).ok().flatten())
        .await
        .ok()
        .flatten()
        .ok_or_else(|| anyhow!("no_key"))
}

fn client() -> anyhow::Result<reqwest::Client> {
    Ok(crate::safe_http::client(WAIT)?)
}

/// Langue au format attendu (« fr », « en », « pt-br »…).
fn clean_lang(lang: &str) -> Option<String> {
    let lang = lang.trim().to_ascii_lowercase();
    let ok =
        (2..=5).contains(&lang.len()) && lang.bytes().all(|b| b.is_ascii_lowercase() || b == b'-');
    ok.then_some(lang)
}

/// Titre à chercher, tiré au besoin d'un nom de fichier.
pub fn clean_query(query: &str) -> String {
    let base = query.rsplit(['/', '\\']).next().unwrap_or(query);
    let base = match base.rsplit_once('.') {
        Some((stem, ext)) if ext.len() <= 4 && !ext.contains(' ') => stem,
        _ => base,
    };
    let spaced: String = base
        .chars()
        .map(|c| if matches!(c, '.' | '_') { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect();
    spaced
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(200)
        .collect()
}

pub async fn search(query: &str, lang: &str) -> anyhow::Result<Vec<Found>> {
    let query = clean_query(query);
    if query.is_empty() {
        bail!("Titre vide.");
    }
    let lang = clean_lang(lang).context("Langue inconnue.")?;
    let key = key().await?;
    let response = client()?
        .get(format!("{API}/subtitles"))
        .query(&[("query", query.as_str()), ("languages", lang.as_str())])
        .header("Api-Key", key)
        .send()
        .await?;
    let json = read_json(response).await?;
    Ok(parse_search(&json))
}

fn parse_search(json: &Value) -> Vec<Found> {
    let Some(items) = json["data"].as_array() else {
        return Vec::new();
    };
    items
        .iter()
        .filter_map(|item| {
            let a = &item["attributes"];
            let file = a["files"].as_array()?.first()?;
            Some(Found {
                file_id: file["file_id"].as_u64()?,
                name: file["file_name"]
                    .as_str()
                    .or(a["release"].as_str())
                    .unwrap_or_default()
                    .chars()
                    .take(200)
                    .collect(),
                language: a["language"]
                    .as_str()
                    .unwrap_or_default()
                    .chars()
                    .take(8)
                    .collect(),
                downloads: a["download_count"].as_u64().unwrap_or(0),
                hearing_impaired: a["hearing_impaired"].as_bool().unwrap_or(false),
            })
        })
        .take(MAX_RESULTS)
        .collect()
}

pub async fn download(file_id: u64) -> anyhow::Result<Downloaded> {
    let key = key().await?;
    let http = client()?;
    let body = serde_json::to_vec(&serde_json::json!({ "file_id": file_id, "sub_format": "srt" }))?;
    let response = http
        .post(format!("{API}/download"))
        .header("Api-Key", key)
        .header("Content-Type", "application/json")
        .header("Accept", "application/json")
        .body(body)
        .send()
        .await?;
    let json = read_json(response).await?;
    let link = json["link"]
        .as_str()
        .context("Réponse inattendue d'OpenSubtitles.")?;
    let link = reqwest::Url::parse(link)?;
    if link.scheme() != "https" {
        bail!("Adresse de téléchargement refusée.");
    }
    let mut file = http.get(link).send().await?.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = file.chunk().await? {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > MAX_FILE {
            bail!("Fichier de sous-titres trop gros.");
        }
    }
    Ok(Downloaded {
        name: json["file_name"]
            .as_str()
            .unwrap_or("sous-titres.srt")
            .chars()
            .take(200)
            .collect(),
        text: decode(&bytes),
        remaining: json["remaining"].as_i64(),
    })
}

async fn read_json(response: reqwest::Response) -> anyhow::Result<Value> {
    let status = response.status();
    let bytes = response.bytes().await?;
    if bytes.len() > MAX_FILE {
        bail!("Réponse trop grosse.");
    }
    let json: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    match status.as_u16() {
        200..=299 => Ok(json),
        401 | 403 => bail!("bad_key"),
        406 | 429 => bail!("quota"),
        _ => bail!(
            "OpenSubtitles a répondu {status}{}",
            json["message"]
                .as_str()
                .map(|m| format!(" : {m}"))
                .unwrap_or_default()
        ),
    }
}

/// UTF-8 si possible, sinon Windows-1252 (fréquent dans les vieux .srt).
pub fn decode(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => bytes.iter().map(|&b| cp1252(b)).collect(),
    }
}

fn cp1252(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž',
        '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
        'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nettoie_un_nom_de_fichier() {
        assert_eq!(
            clean_query("Films/Sintel.2010.1080p_x264.mkv"),
            "Sintel 2010 1080p x264"
        );
        assert_eq!(clean_query("  Le Voyage  "), "Le Voyage");
    }

    #[test]
    fn langues_acceptees() {
        assert_eq!(clean_lang("FR").as_deref(), Some("fr"));
        assert_eq!(clean_lang("pt-br").as_deref(), Some("pt-br"));
        assert!(clean_lang("fr&x=1").is_none());
    }

    #[test]
    fn lit_les_resultats() {
        let json = serde_json::json!({ "data": [
            { "attributes": { "language": "fr", "download_count": 12, "hearing_impaired": true,
              "release": "Sintel.2010", "files": [ { "file_id": 42, "file_name": "sintel.fr.srt" } ] } },
            { "attributes": { "language": "fr", "files": [] } }
        ]});
        let found = parse_search(&json);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].file_id, 42);
        assert_eq!(found[0].name, "sintel.fr.srt");
        assert!(found[0].hearing_impaired);
    }

    #[test]
    fn decode_le_latin() {
        assert_eq!(decode(b"\xEF\xBB\xBFcaf\xC3\xA9"), "café");
        assert_eq!(decode(b"caf\xE9 \x93ok\x94"), "café “ok”");
    }
}
