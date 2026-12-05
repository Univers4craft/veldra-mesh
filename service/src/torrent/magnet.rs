//! Ajout d'un lien magnet sans bloquer l'interface.

use std::time::Instant;

use librqbit::api::TorrentIdOrHash;
use librqbit::{AddTorrent, AddTorrentOptions, Magnet};
use veldra_core::settings::Settings;

use super::{parse_hash, Engine, Pending};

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
        // Un fichier .torrent fourni par la source (paramètre `xs`) donne
        // les métadonnées tout de suite, sans attendre les pairs.
        // Mieux encore : le .torrent d'un dossier de l'utilisateur.
        let add = match super::local::torrent_bytes(&hash) {
            Some(bytes) => AddTorrent::from_bytes(bytes),
            None => AddTorrent::from_url(torrent_url(magnet).unwrap_or_else(|| magnet.to_owned())),
        };
        let key = hash.clone();
        self.rt.spawn(async move {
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
}
