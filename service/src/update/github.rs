//! Mises à jour par GitHub : la dernière Release publique du dépôt
//! `veldra-opensource/veldra-mesh`.
//!
//! Chaque Release contient la fiche de version signée `maj-signee.json`
//! (même format et même vérification que de pair à pair : signature d'une
//! clé de publication, empreinte SHA-256 et taille de chaque binaire) et
//! les binaires eux-mêmes (`maj-<plateforme>-<nom>`), ajoutés par le
//! workflow « Paquets » après validation du créateur. HTTPS et le compte
//! GitHub ne suffisent pas : une Release sans signature valide est ignorée.
//!
//! Les anciens manifestes non signés (`maj-<plateforme>.json`) restent dans
//! les Releases pour les versions d'avant, mais ne sont plus lus.

use std::collections::HashMap;
use std::time::Duration;

use serde::Deserialize;
use veldra_core::release::{Package, Release};

/// Dépôt public d'où viennent les versions.
pub const REPO: &str = "veldra-opensource/veldra-mesh";
/// Fiche de version signée jointe à chaque Release.
pub const SIGNED: &str = "maj-signee.json";
const MAX_RELEASE_BYTES: u64 = 256 * 1024;
const MAX_API_BYTES: u64 = 2 * 1024 * 1024;
/// Seuls ces fichiers peuvent être remplacés par une mise à jour.
pub const ALLOWED: [&str; 4] = ["veldra", "veldrad", "veldra.exe", "veldrad.exe"];

/// Nom du fichier joint à la Release pour un binaire d'une plateforme.
pub fn asset_name(platform: &str, name: &str) -> String {
    format!("maj-{platform}-{name}")
}

/// Refuse un paquet qui remplacerait autre chose que les deux programmes.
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

/// Dernière Release trouvée pour ce système.
pub struct Found {
    /// Fiche de version, signature vérifiée.
    pub release: Release,
    /// Nom du fichier joint → adresse de téléchargement.
    pub assets: HashMap<String, String>,
}

/// Pourquoi GitHub n'a pas répondu.
#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    /// Le dépôt n'existe plus ou n'est plus public : inutile d'insister.
    RepoGone,
    /// GitHub ne répond pas (réseau, panne) : peut-être passager.
    Unreachable(String),
    /// Autre souci (limite de requêtes, Release incomplète…) : on réessaiera.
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

/// Lit la dernière Release du dépôt. `Ok(None)` : le dépôt répond mais n'a
/// pas encore de version signée pour ce système.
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
        // Pas de Release, ou plus de dépôt : on regarde lequel des deux.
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
    let prefix = format!("https://github.com/{REPO}/releases/download/");
    let assets: HashMap<String, String> = api
        .assets
        .into_iter()
        .filter(|a| starts_with_ignore_case(&a.browser_download_url, &prefix))
        .map(|a| (a.name, a.browser_download_url))
        .collect();
    let Some(url) = assets.get(SIGNED) else {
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

/// GitHub renvoie le nom du compte avec sa casse d'origine
/// (« Veldra-opensource ») : la comparaison ignore donc la casse.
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

/// Télécharge un fichier joint (au plus `max` octets).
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
    fn seuls_les_deux_programmes() {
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
    fn liens_de_telechargement_sans_tenir_compte_de_la_casse() {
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
