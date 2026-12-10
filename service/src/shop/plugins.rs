//! Installed plugins: the list the interface reads at startup (manifest
//! of each), the files served to their iframe, and the "trial"
//! plugin that a creator loads from their PC without publishing it.
//!
//! Nothing runs here: the service verifies the archive and returns its
//! files. It is the interface that isolates the plugin (iframe with no access to the
//! rest of the page, see docs/PLUGINS.md).

use serde_json::{json, Value};
use veldra_core::shop::plugin::{read_file, read_manifest, Manifest};
use veldra_core::shop::{Form, Item};

use super::Shop;

/// Identifier reserved for the trial plugin (never drawn at random: a
/// publication that took it would not be served in its place).
pub const TEST_ID: &str = "00000000000000000000000000000000";
const TEST_FILE: &str = "essai.zip";

impl Shop {
    fn test_path(&self) -> std::path::PathBuf {
        self.dir.join(TEST_FILE)
    }

    /// Bytes of the archive of an installed plugin, or of the trial one.
    fn plugin_bytes(&self, id: &str) -> Option<Vec<u8>> {
        if id == TEST_ID {
            return std::fs::read(self.test_path()).ok();
        }
        let sha = {
            let store = self.store();
            let item = store.get(id)?;
            let inst = store.installed.get(id)?;
            // A plugin revoked from all Veldra instances no longer opens.
            if item.body.form != Form::Plugin || store.revoked(id, inst.version).is_some() {
                return None;
            }
            inst.package.clone()
        };
        std::fs::read(self.package_path(&sha)).ok()
    }

    /// Installed plugins (and the trial one), with their manifest.
    pub fn plugins(&self) -> Vec<Value> {
        let installed: Vec<(Item, String)> = {
            let store = self.store();
            store
                .installed
                .iter()
                .filter(|(id, inst)| store.revoked(id, inst.version).is_none())
                .filter_map(|(id, inst)| Some((store.get(id)?.clone(), inst.package.clone())))
                .filter(|(item, _)| item.body.form == Form::Plugin)
                .collect()
        };
        let mut list: Vec<Value> = installed
            .into_iter()
            .filter_map(|(item, sha)| {
                let bytes = std::fs::read(self.package_path(&sha)).ok()?;
                let manifest = read_manifest(&bytes).ok()?;
                Some(view(
                    &item.body.id,
                    &manifest,
                    &item.body.publisher_name,
                    false,
                ))
            })
            .collect();
        if let Some(manifest) = self.test_manifest() {
            list.push(view(TEST_ID, &manifest, "", true));
        }
        list
    }

    fn test_manifest(&self) -> Option<Manifest> {
        read_manifest(&std::fs::read(self.test_path()).ok()?).ok()
    }

    /// A file of an installed plugin, for its iframe.
    pub fn plugin_file(&self, id: &str, path: &str) -> Option<(String, Vec<u8>)> {
        let bytes = self.plugin_bytes(id)?;
        let (mime, data) = read_file(&bytes, path)?;
        Some((mime.to_owned(), data))
    }

    /// Loads a trial plugin (replaces the previous one). It stays on this
    /// PC, is sent to no one, and is removed by `remove_test`.
    pub fn load_test(&self, bytes: &[u8]) -> Result<Value, String> {
        let manifest = read_manifest(bytes).map_err(str::to_owned)?;
        veldra_core::fsutil::write_private(&self.test_path(), bytes)
            .map_err(|_| "Impossible d'enregistrer l'archive.")?;
        Ok(view(TEST_ID, &manifest, "", true))
    }

    pub fn remove_test(&self) {
        let _ = std::fs::remove_file(self.test_path());
    }
}

/// Reading of an archive received for a publication: verified, and its
/// manifest returned to fill in the article (version, permissions).
pub fn manifest_of(bytes: &[u8]) -> Result<Manifest, String> {
    read_manifest(bytes).map_err(str::to_owned)
}

fn view(id: &str, m: &Manifest, publisher_name: &str, test: bool) -> Value {
    json!({
        "id": id,
        "name": m.name,
        "version": m.version,
        "publisher_name": publisher_name,
        "permissions": m.permissions,
        "entry": m.entry,
        "menu": m.menu,
        "home": m.home,
        "theme": m.theme,
        "test": test,
    })
}
