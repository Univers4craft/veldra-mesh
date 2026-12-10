//! Updates through GitHub: the latest public Release of the repository
//! `veldra-opensource/veldra-mesh`.
//!
//! Each Release contains the signed version listing `maj-signee.json`
//! (same format and same verification as peer to peer: signature of a
//! publication key, SHA-256 fingerprint and size of each binary) and
//! the binaries themselves (`maj-<platform>-<name>`), added by the
//! "Paquets" workflow after the creator's approval. HTTPS and the GitHub
//! account are not enough: a Release without a valid signature is ignored.
//!
//! The old unsigned manifests (`maj-<plateforme>.json`) remain in
//! the Releases for earlier versions, but are no longer read.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use veldra_core::release::{Package, Release};

/// Public repository the versions come from.
pub const REPO: &str = "veldra-opensource/veldra-mesh";
/// Signed version listing attached to each Release.
pub const SIGNED: &str = "maj-signee.json";
/// Signed listing of the server-only versions (tags `serveur-vX.Y.Z`,
/// "Serveur" workflow). These Releases are never the repository's "latest":
/// the application does not see them.
pub const SIGNED_SERVER: &str = "maj-serveur-signee.json";
/// Prefix of the tags of server versions.
pub const SERVER_TAG: &str = "serveur-v";
const MAX_RELEASE_BYTES: u64 = 256 * 1024;
const MAX_API_BYTES: u64 = 2 * 1024 * 1024;
/// Only these files can be replaced by an update.
pub const ALLOWED: [&str; 4] = ["veldra", "veldrad", "veldra.exe", "veldrad.exe"];

/// Name of the file attached to the Release for a platform's binary.
pub fn asset_name(platform: &str, name: &str) -> String {
    format!("maj-{platform}-{name}")
}

/// Refuses a package that would replace anything other than the two programs.
pub fn check_package(package: &Package) -> Result<(), String> {
    match package
        .files
        .iter()
        .find(|f| !ALLOWED.contains(&f.name.as_str()))
    {
        Some(f) => Err(format!("mise à jour : fichier refusé ({})", f.name)),
        None => Ok(()),
    }
}

/// Latest Release found for this system.
pub struct Found {
    /// Version listing, signature verified.
    pub release: Release,
    /// File name attached → download address.
    pub assets: HashMap<String, String>,
}

/// Why GitHub did not answer.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// The repository no longer exists or is no longer public: no point insisting.
    RepoGone,
    /// GitHub does not answer (network, outage): maybe temporary.
    Unreachable(String),
    /// Other trouble (rate limit, incomplete Release…): we will try again.
    Other(String),
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Failure::RepoGone => write!(f, "dépôt GitHub inaccessible"),
            Failure::Unreachable(e) => write!(f, "GitHub injoignable : {e}"),
            Failure::Other(e) => write!(f, "{e}"),
        }
    }
}

#[derive(Deserialize)]
struct ApiRelease {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
}

pub fn client() -> Result<reqwest::Client, String> {
    crate::vpn::client()
        .user_agent(concat!("veldra-mesh/", env!("CARGO_PKG_VERSION")))
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())
}

/// Reads the latest Release of the repository. `Ok(None)`: the repository answers but
/// has no signed version yet for this system.
pub async fn latest(client: &reqwest::Client, platform: &str) -> Result<Option<Found>, Failure> {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| Failure::Unreachable(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {}
        // No Release, or no more repository: we check which of the two.
        404 => return repo_exists(client).await.map(|()| None),
        451 => return Err(Failure::RepoGone),
        403 | 429 => {
            return Err(Failure::Other(
                "GitHub limite les requêtes, nouvel essai plus tard".into(),
            ))
        }
        s if s >= 500 => return Err(Failure::Unreachable(format!("GitHub répond {s}"))),
        s => return Err(Failure::Other(format!("GitHub répond {s}"))),
    }
    let raw = read_limited(resp, MAX_API_BYTES)
        .await
        .map_err(Failure::Unreachable)?;
    let api: ApiRelease = serde_json::from_slice(&raw)
        .map_err(|e| Failure::Other(format!("réponse GitHub illisible : {e}")))?;
    signed_release(client, api, SIGNED, platform).await
}

/// Latest server-only version (Docker, NAS or Linux relay), among
/// the recent Releases whose tag starts with `serveur-v`.
/// `Ok(None)`: none for this system.
pub async fn latest_server(
    client: &reqwest::Client,
    platform: &str,
) -> Result<Option<(String, Found)>, Failure> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=15");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| Failure::Unreachable(e.to_string()))?;
    match resp.status().as_u16() {
        200 => {}
        404 | 410 | 451 => return Err(Failure::RepoGone),
        403 | 429 => {
            return Err(Failure::Other(
                "GitHub limite les requêtes, nouvel essai plus tard".into(),
            ))
        }
        s if s >= 500 => return Err(Failure::Unreachable(format!("GitHub répond {s}"))),
        s => return Err(Failure::Other(format!("GitHub répond {s}"))),
    }
    let raw = read_limited(resp, MAX_API_BYTES * 4)
        .await
        .map_err(Failure::Unreachable)?;
    let list: Vec<ApiRelease> = serde_json::from_slice(&raw)
        .map_err(|e| Failure::Other(format!("réponse GitHub illisible : {e}")))?;
    // GitHub gives them from the most recent to the oldest.
    let Some(api) = list
        .into_iter()
        .find(|r| !r.draft && server_version_of(&r.tag_name).is_some())
    else {
        return Ok(None);
    };
    let version = server_version_of(&api.tag_name).unwrap_or_default();
    Ok(signed_release(client, api, SIGNED_SERVER, platform)
        .await?
        .map(|found| (version, found)))
}

/// A published server version, for the history shown in
/// the application (name and date of the GitHub Release, unsigned: nothing
/// depends on it).
#[derive(Clone, Debug, serde::Serialize)]
pub struct ServerEntry {
    pub version: String,
    /// "2026-12-06".
    pub date: String,
    /// What the version brings (Release name without "Serveur X.Y.Z").
    pub notes: String,
}

/// The latest server versions (at most 5).
pub async fn server_history(client: &reqwest::Client) -> Result<Vec<ServerEntry>, Failure> {
    let url = format!("https://api.github.com/repos/{REPO}/releases?per_page=15");
    let resp = client
        .get(&url)
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| Failure::Unreachable(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(Failure::Other(format!(
            "GitHub répond {}",
            resp.status().as_u16()
        )));
    }
    let raw = read_limited(resp, MAX_API_BYTES * 4)
        .await
        .map_err(Failure::Unreachable)?;
    let list: Vec<ApiRelease> = serde_json::from_slice(&raw)
        .map_err(|e| Failure::Other(format!("réponse GitHub illisible : {e}")))?;
    Ok(history_of(list))
}

fn history_of(list: Vec<ApiRelease>) -> Vec<ServerEntry> {
    list.into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            let version = server_version_of(&r.tag_name)?;
            let date: String = r
                .published_at
                .unwrap_or_default()
                .chars()
                .take(10)
                .collect();
            let name = r.name.unwrap_or_default();
            let notes = name
                .split_once(['—', ':'])
                .map(|(_, n)| n.trim().to_owned())
                .unwrap_or_default()
                .chars()
                .take(200)
                .collect();
            Some(ServerEntry {
                version,
                date,
                notes,
            })
        })
        .take(5)
        .collect()
}

/// "serveur-v1.4.0" → "1.4.0".
pub fn server_version_of(tag: &str) -> Option<String> {
    let v = tag.strip_prefix(SERVER_TAG)?;
    let parts: Vec<&str> = v.split('.').collect();
    (parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit())))
    .then(|| v.to_owned())
}

/// Reads and verifies the signed listing `signed` of a Release, and makes sure
/// the binaries of this system are attached.
async fn signed_release(
    client: &reqwest::Client,
    api: ApiRelease,
    signed: &str,
    platform: &str,
) -> Result<Option<Found>, Failure> {
    let prefix = format!("https://github.com/{REPO}/releases/download/");
    let assets: HashMap<String, String> = api
        .assets
        .into_iter()
        .filter(|a| starts_with_ignore_case(&a.browser_download_url, &prefix))
        .map(|a| (a.name, a.browser_download_url))
        .collect();
    let Some(url) = assets.get(signed) else {
        return Ok(None);
    };
    let raw = download(client, url, MAX_RELEASE_BYTES)
        .await
        .map_err(Failure::Unreachable)?;
    let release: Release = serde_json::from_slice(&raw)
        .map_err(|e| Failure::Other(format!("fiche de version GitHub illisible : {e}")))?;
    release
        .verify()
        .map_err(|e| Failure::Other(format!("Release GitHub refusée : {e}")))?;
    let Some(package) = release.package(platform) else {
        return Ok(None);
    };
    check_package(package).map_err(Failure::Other)?;
    if let Some(missing) = package
        .files
        .iter()
        .map(|f| asset_name(platform, &f.name))
        .find(|a| !assets.contains_key(a))
    {
        return Err(Failure::Other(format!(
            "Release GitHub incomplète : {missing} manquant"
        )));
    }
    Ok(Some(Found { release, assets }))
}

/// GitHub returns the account name with its original case
/// ("Veldra-opensource"): the comparison therefore ignores case.
fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

async fn repo_exists(client: &reqwest::Client) -> Result<(), Failure> {
    let resp = client
        .get(format!("https://api.github.com/repos/{REPO}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| Failure::Unreachable(e.to_string()))?;
    match resp.status().as_u16() {
        200 => Ok(()),
        404 | 410 | 451 => Err(Failure::RepoGone),
        s => Err(Failure::Other(format!("GitHub répond {s}"))),
    }
}

/// Downloads an attached file (at most `max` bytes).
pub async fn download(client: &reqwest::Client, url: &str, max: u64) -> Result<Vec<u8>, String> {
    let resp = client
        .get(url)
        .timeout(Duration::from_secs(600))
        .send()
        .await
        .map_err(|e| e.to_string())?
        .error_for_status()
        .map_err(|e| e.to_string())?;
    read_limited(resp, max).await
}

async fn read_limited(mut resp: reqwest::Response, max: u64) -> Result<Vec<u8>, String> {
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        raw.extend_from_slice(&chunk);
        if raw.len() as u64 > max {
            return Err("réponse trop lourde".into());
        }
    }
    Ok(raw)
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::release::ReleaseFile;

    #[test]
    fn only_the_two_programs() {
        let file = |name: &str| ReleaseFile {
            name: name.into(),
            sha256: "a".repeat(64),
            size: 1,
        };
        let mut p = Package {
            platform: "linux-x86_64".into(),
            files: vec![file("veldra"), file("veldrad")],
        };
        assert!(check_package(&p).is_ok());
        p.files.push(file("libc.so.6"));
        assert!(check_package(&p).is_err());
        assert_eq!(
            asset_name("windows-x86", "veldra.exe"),
            "maj-windows-x86-veldra.exe"
        );
    }

    #[test]
    fn server_version_history() {
        let raw = r#"[
            {"tag_name":"serveur-v1.4.0","name":"Serveur 1.4.0 — Mode petit NAS","published_at":"2026-12-06T04:00:00Z","draft":false,"assets":[]},
            {"tag_name":"v0.4.0","name":"Veldra Mesh v0.4.0","published_at":"2026-12-05T10:00:00Z","assets":[]},
            {"tag_name":"serveur-v1.3.9","name":"Serveur 1.3.9","published_at":"2026-12-04T10:00:00Z","draft":true,"assets":[]},
            {"tag_name":"serveur-v1.3.2","name":"Serveur 1.3.2 : Veille plus économe","published_at":"2026-12-02T10:00:00Z","assets":[]}
        ]"#;
        let list: Vec<ApiRelease> = serde_json::from_str(raw).unwrap();
        let h = history_of(list);
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].version, "1.4.0");
        assert_eq!(h[0].date, "2026-12-06");
        assert_eq!(h[0].notes, "Mode petit NAS");
        assert_eq!(h[1].notes, "Veille plus économe");
    }

    #[test]
    fn server_tags() {
        assert_eq!(
            server_version_of("serveur-v1.4.0").as_deref(),
            Some("1.4.0")
        );
        assert_eq!(server_version_of("v0.4.0"), None);
        assert_eq!(server_version_of("serveur-v1.4"), None);
        assert_eq!(server_version_of("serveur-v1.4.x"), None);
    }

    #[test]
    fn download_links_case_insensitive() {
        let prefix = format!("https://github.com/{REPO}/releases/download/");
        let url = "https://github.com/Veldra-opensource/veldra-mesh/releases/download/v0.3.0/maj-signee.json";
        assert!(starts_with_ignore_case(url, &prefix));
        assert!(!starts_with_ignore_case(
            "https://github.com/autre/veldra-mesh/releases/download/v0.3.0/maj-signee.json",
            &prefix
        ));
        assert!(!starts_with_ignore_case("https://github.com/é", &prefix));
    }
}
