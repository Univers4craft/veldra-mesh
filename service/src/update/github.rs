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
/// Fiche signée des versions du serveur seul (étiquettes `serveur-vX.Y.Z`,
/// workflow « Serveur »). Ces Releases ne sont jamais « la dernière » du
/// dépôt : l'application ne les voit pas.
pub const SIGNED_SERVER: &str = "maj-serveur-signee.json";
/// Préfixe des étiquettes des versions du serveur.
pub const SERVER_TAG: &str = "serveur-v";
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
    signed_release(client, api, SIGNED, platform).await
}

/// Dernière version du serveur seul (relais Docker, NAS ou Linux), parmi
/// les Releases récentes dont l'étiquette commence par `serveur-v`.
/// `Ok(None)` : aucune pour ce système.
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
    // GitHub les donne de la plus récente à la plus ancienne.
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

/// Une version du serveur publiée, pour l'historique affiché dans
/// l'application (nom et date de la Release GitHub, non signés : rien
/// n'en dépend).
#[derive(Clone, Debug, serde::Serialize)]
pub struct ServerEntry {
    pub version: String,
    /// « 2026-12-06 ».
    pub date: String,
    /// Ce que la version apporte (nom de la Release sans « Serveur X.Y.Z »).
    pub notes: String,
}

/// Les dernières versions du serveur (au plus 5).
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

/// « serveur-v1.4.0 » → « 1.4.0 ».
pub fn server_version_of(tag: &str) -> Option<String> {
    let v = tag.strip_prefix(SERVER_TAG)?;
    let parts: Vec<&str> = v.split('.').collect();
    (parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit())))
    .then(|| v.to_owned())
}

/// Lit et vérifie la fiche signée `signed` d'une Release, et s'assure que
/// les binaires de ce système y sont joints.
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
    fn historique_des_versions_du_serveur() {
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
    fn etiquettes_du_serveur() {
        assert_eq!(
            server_version_of("serveur-v1.4.0").as_deref(),
            Some("1.4.0")
        );
        assert_eq!(server_version_of("v0.4.0"), None);
        assert_eq!(server_version_of("serveur-v1.4"), None);
        assert_eq!(server_version_of("serveur-v1.4.x"), None);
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
