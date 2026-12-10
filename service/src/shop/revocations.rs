//! Plugin revocation list (see `veldra_core::boutique::revocation`):
//! fetched from GitHub (the repository's "retraits" Release), and from Veldra to
//! Veldra as a fallback. A revoked plugin no longer opens, no longer installs
//! and no longer updates; the user is notified.

use std::net::SocketAddrV4;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use veldra_core::shop::revocation::{Revocations, MAX_BYTES};
use veldra_core::shop::Form;

use super::Shop;
use crate::import::text::now;

/// File attached to the `retraits` Release of the public repository.
pub const GITHUB_URL: &str =
    "https://github.com/veldra-opensource/veldra-mesh/releases/download/retraits/retraits-plugins.json";
/// GitHub is queried at most every 6 hours.
const GITHUB_EVERY: u64 = 6 * 3600;

impl Shop {
    /// Takes a received list if it is signed and newer than
    /// ours. Returns `true` if it replaced ours.
    pub fn receive_revocations(&self, raw: &[u8]) -> bool {
        if raw.len() > MAX_BYTES {
            return false;
        }
        let Ok(list) = serde_json::from_slice::<Revocations>(raw) else {
            return false;
        };
        if !self.verify_revocations(&list) {
            return false;
        }
        let pulled: Vec<(String, String)> = {
            let mut store = self.store();
            if !store.accept_revocations(list) {
                return false;
            }
            store
                .installed
                .iter()
                .filter_map(|(id, inst)| {
                    let item = store.get(id)?;
                    let reason = store.revoked(id, inst.version)?;
                    (item.body.form == Form::Plugin).then(|| (item.body.name.clone(), reason))
                })
                .collect()
        };
        self.save(false);
        for (name, reason) in pulled {
            crate::home::notify::push(
                "plugin_retire",
                &[("name", &name), ("reason", &reason)],
                Some("app:boutique"),
            );
        }
        true
    }

    #[cfg(not(test))]
    fn verify_revocations(&self, list: &Revocations) -> bool {
        list.verify()
    }

    /// Trials sign with their own publication key.
    #[cfg(test)]
    fn verify_revocations(&self, list: &Revocations) -> bool {
        let keys = self.test_release_keys.read().unwrap().clone();
        let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
        list.verify_with(&keys)
    }

    /// List kept, as received, to serve it to peers.
    pub fn revocations_json(&self) -> Option<String> {
        self.store()
            .revocations
            .as_ref()
            .and_then(|l| serde_json::to_string(l).ok())
    }

    /// Asks a peer for its list.
    pub async fn pull_revocations(&self, client: &reqwest::Client, peer: SocketAddrV4) {
        let url = format!("http://{peer}/v1/boutique/retraits");
        if let Ok(raw) = super::fetch::get_bytes(client, &url, MAX_BYTES).await {
            self.receive_revocations(&raw);
        }
    }

    /// Queries GitHub, at most every 6 hours.
    pub fn check_revocations_github(self: &Arc<Self>) {
        if cfg!(test) {
            return;
        }
        let at = now();
        let last = self.revocations_checked.load(Ordering::Relaxed);
        if at.saturating_sub(last) < GITHUB_EVERY {
            return;
        }
        self.revocations_checked.store(at, Ordering::Relaxed);
        let this = self.clone();
        self.rt.spawn(async move {
            let Ok(client) = crate::update::github::client() else {
                return;
            };
            // 404 until a list has been published: nothing to do.
            if let Ok(raw) =
                crate::update::github::download(&client, GITHUB_URL, MAX_BYTES as u64).await
            {
                this.receive_revocations(&raw);
            }
        });
    }
}
