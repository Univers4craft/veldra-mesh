//! Ajout d'un lien magnet sans bloquer l'interface.

use std::time::{Duration, Instant};

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet};
use veldra_core::settings::Settings;

use super::{parse_hash, Engine, Pending};

/// Un .torrent annoncé par `xs` ne dépasse pas cette taille.
const MAX_XS_BYTES: usize = 4 * 1024 * 1024;

impl Engine {
    /// Ajoute un lien magnet sans attendre ses métadonnées, qui peuvent
    /// mettre plusieurs minutes à arriver des pairs.
    pub fn add_magnet(&self, magnet: &str, settings: &Settings) -> anyhow::Result<String> {
        let parsed = Magnet::parse(magnet)
            .map_err(|_| anyhow::anyhow!("Ce n'est pas un lien magnet valide."))?;
        let hash = parsed
            .as_id20()
            .ok_or_else(|| {
                anyhow::anyhow!("Seuls les liens magnet BitTorrent v1 sont pris en charge.")
            })?
            .as_string();
        if self
            .session
            .get(TorrentIdOrHash::Hash(parse_hash(&hash)?))
            .is_some()
        {
            return Ok(hash);
        }
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.get(&hash).is_some_and(|p| p.error.is_none()) {
                return Ok(hash);
            }
            let name = parsed
                .name
                .clone()
                .unwrap_or_else(|| "Récupération des informations…".into());
            pending.insert(
                hash.clone(),
                Pending {
                    name,
                    error: None,
                    since: Instant::now(),
                    relaunch: Some(super::entraide::Relaunch {
                        output_folder: Some(settings.download_dir.to_string_lossy().into_owned()),
                        only_files: None,
                    }),
                },
            );
        }
        let opts = AddTorrentOptions {
            output_folder: Some(settings.download_dir.to_string_lossy().into_owned()),
            // Fichiers d'un ancien essai déjà sur le disque : vérifiés et repris.
            overwrite: true,
            ..Default::default()
        };
        let session = self.session.clone();
        let pending = self.pending.clone();
        let local = super::local::torrent_bytes(&hash);
        let magnet = without_local_trackers(magnet);
        let key = hash.clone();
        self.rt.spawn(async move {
            // Le .torrent d'un dossier de l'utilisateur, ou celui fourni par
            // la source (paramètre `xs`), donne les métadonnées tout de
            // suite, sans attendre les pairs.
            let add = match local {
                Some(bytes) => AddTorrent::from_bytes(bytes),
                None => source_or_magnet(&magnet, &key).await,
            };
            let result = session.add_torrent(add, Some(opts)).await;
            let cancelled = {
                let mut pending = pending.lock().unwrap_or_else(|e| e.into_inner());
                match &result {
                    Ok(_) => pending.remove(&key).is_none(),
                    Err(e) => {
                        if let Some(p) = pending.get_mut(&key) {
                            p.error = Some(format!("{e:#}"));
                        }
                        false
                    }
                }
            };
            // Annulé pendant la recherche : on retire ce qui vient d'arriver.
            if cancelled {
                if let Ok(h) = parse_hash(&key) {
                    let _ = session.delete(TorrentIdOrHash::Hash(h), false).await;
                }
            }
        });
        Ok(hash)
    }
}

/// Le .torrent donné en `xs` s'il est sûr et correspond au lien, sinon le
/// lien magnet seul (métadonnées par les pairs).
pub(super) async fn source_or_magnet(magnet: &str, hash: &str) -> AddTorrent<'static> {
    if let Some(url) = torrent_url(magnet) {
        match fetch_torrent(&url, hash).await {
            Ok(bytes) => return AddTorrent::from_bytes(bytes),
            Err(e) => eprintln!(
                "torrent : .torrent de la source écarté ({e:#}), métadonnées par les pairs"
            ),
        }
    }
    AddTorrent::from_url(magnet.to_owned())
}

/// Télécharge le .torrent d'une adresse `xs`. Elle vient d'une fiche, donc
/// de n'importe qui : client des adresses publiques seulement (DNS et
/// redirections vérifiés, VPN respecté), taille bornée, et le fichier doit
/// être celui du lien magnet (même empreinte), sinon on téléchargerait autre
/// chose que ce que la fiche affiche.
async fn fetch_torrent(url: &str, hash: &str) -> anyhow::Result<Vec<u8>> {
    let parsed = reqwest::Url::parse(url)?;
    anyhow::ensure!(
        crate::safe_http::url_allowed(&parsed),
        "adresse locale refusée"
    );
    let client = crate::safe_http::client(Duration::from_secs(30))?;
    let mut resp = client.get(parsed).send().await?.error_for_status()?;
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        out.extend_from_slice(&chunk);
        anyhow::ensure!(out.len() <= MAX_XS_BYTES, "fichier .torrent trop gros");
    }
    check_matches(&out, hash)?;
    Ok(out)
}

/// Le .torrent est bien celui de l'empreinte `hash`.
fn check_matches(torrent: &[u8], hash: &str) -> anyhow::Result<()> {
    let meta = librqbit::torrent_from_bytes(torrent)?;
    anyhow::ensure!(
        meta.info_hash.as_string().eq_ignore_ascii_case(hash),
        "le .torrent ne correspond pas au lien magnet"
    );
    Ok(())
}

/// Retire les trackers (`tr=`) qui visent ce PC ou le réseau local : un lien
/// magnet vient d'une fiche, donc de n'importe qui, et ses annonces ne
/// doivent pas servir à joindre la box ou les appareils de la maison.
pub(super) fn without_local_trackers(magnet: &str) -> String {
    let Some((head, query)) = magnet.split_once('?') else {
        return magnet.to_owned();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|p| match p.strip_prefix("tr=") {
            Some(tr) => public_tracker(&crate::import::text::decode(tr)),
            None => true,
        })
        .collect();
    format!("{head}?{}", kept.join("&"))
}

fn public_tracker(url: &str) -> bool {
    let Ok(url) = reqwest::Url::parse(url) else {
        return false;
    };
    match url.host() {
        Some(url::Host::Ipv4(ip)) => veldra_core::network::is_public_ip(ip.into()),
        Some(url::Host::Ipv6(ip)) => veldra_core::network::is_public_ip(ip.into()),
        // `udp://` n'est pas un schéma connu de `url` : l'hôte reste du
        // texte, même quand c'est une adresse IP.
        Some(url::Host::Domain(d)) => match d.trim_matches(['[', ']']).parse() {
            Ok(ip) => veldra_core::network::is_public_ip(ip),
            Err(_) => {
                let d = d.to_ascii_lowercase();
                d != "localhost" && !d.ends_with(".localhost") && !d.ends_with(".local")
            }
        },
        None => false,
    }
}

/// Adresse http(s) du fichier .torrent donnée en `xs` dans un lien magnet.
pub(super) fn torrent_url(magnet: &str) -> Option<String> {
    let query = magnet.split_once('?')?.1;
    query
        .split('&')
        .filter_map(|p| p.strip_prefix("xs="))
        .map(crate::import::text::decode)
        .find(|u| u.starts_with("https://") || u.starts_with("http://"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_l_adresse_du_fichier_torrent() {
        let m = "magnet:?xt=urn:btih:ab&dn=X&xs=https%3A%2F%2Farchive.org%2Fdownload%2Fx%2Fx_archive.torrent";
        assert_eq!(
            torrent_url(m).as_deref(),
            Some("https://archive.org/download/x/x_archive.torrent")
        );
        assert_eq!(torrent_url("magnet:?xt=urn:btih:ab&xs=urn:x"), None);
    }

    #[test]
    fn un_torrent_d_une_autre_empreinte_est_refuse() {
        let torrent =
            b"d4:infod6:lengthi1e4:name1:x12:piece lengthi16384e6:pieces20:aaaaaaaaaaaaaaaaaaaaee";
        let hash = librqbit::torrent_from_bytes(&torrent[..])
            .unwrap()
            .info_hash
            .as_string();
        assert!(check_matches(torrent, &hash).is_ok());
        assert!(check_matches(torrent, &hash.to_uppercase()).is_ok());
        assert!(check_matches(torrent, &"0".repeat(40)).is_err());
        assert!(check_matches(b"pas un torrent", &hash).is_err());
    }

    #[test]
    fn une_adresse_locale_n_est_pas_telechargee() {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        for url in [
            "http://127.0.0.1:47811/v1/status",
            "http://192.168.1.1/x.torrent",
            "http://localhost/x.torrent",
        ] {
            let err = rt
                .block_on(fetch_torrent(url, &"0".repeat(40)))
                .unwrap_err();
            assert!(err.to_string().contains("locale"), "{url} : {err}");
        }
    }

    #[test]
    fn les_trackers_du_reseau_local_sont_retires() {
        let m = "magnet:?xt=urn:btih:ab&tr=udp%3A%2F%2F192.168.1.1%3A80&dn=X\
                 &tr=udp%3A%2F%2Ftracker.example.org%3A1337&tr=http%3A%2F%2Flocalhost%2Fa\
                 &tr=http%3A%2F%2F127.0.0.1%3A47811%2Fv1";
        assert_eq!(
            without_local_trackers(m),
            "magnet:?xt=urn:btih:ab&dn=X&tr=udp%3A%2F%2Ftracker.example.org%3A1337"
        );
    }
}
