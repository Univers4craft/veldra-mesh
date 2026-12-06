//! Plugins installés : la liste que l'interface lit au démarrage (manifeste
//! de chacun), les fichiers servis à leur iframe, et le plugin « à
//! l'essai » qu'un créateur charge depuis son PC sans le publier.
//!
//! Rien ne s'exécute ici : le service vérifie l'archive et rend ses
//! fichiers. C'est l'interface qui isole le plugin (iframe sans accès au
//! reste de la page, voir docs/PLUGINS.md).

use serde_json::{json, Value};
use veldra_core::boutique::plugin::{read_file, read_manifest, Manifest};
use veldra_core::boutique::{Form, Item};

use super::Boutique;

/// Identifiant réservé au plugin à l'essai (jamais tiré au hasard : une
/// publication qui le prendrait ne serait pas servie à sa place).
pub const TEST_ID: &str = "00000000000000000000000000000000";
const TEST_FILE: &str = "essai.zip";

impl Boutique {
    fn test_path(&self) -> std::path::PathBuf {
        self.dir.join(TEST_FILE)
    }

    /// Octets de l'archive d'un plugin installé, ou de celui à l'essai.
    fn plugin_bytes(&self, id: &str) -> Option<Vec<u8>> {
        if id == TEST_ID {
            return std::fs::read(self.test_path()).ok();
        }
        let sha = {
            let store = self.store();
            let item = store.get(id)?;
            let inst = store.installed.get(id)?;
            // Un plugin retiré de toutes les Veldra ne s'ouvre plus.
            if item.body.form != Form::Plugin || store.revoked(id, inst.version).is_some() {
                return None;
            }
            inst.package.clone()
        };
        std::fs::read(self.package_path(&sha)).ok()
    }

    /// Plugins installés (et celui à l'essai), avec leur manifeste.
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

    /// Un fichier d'un plugin installé, pour son iframe.
    pub fn plugin_file(&self, id: &str, path: &str) -> Option<(String, Vec<u8>)> {
        let bytes = self.plugin_bytes(id)?;
        let (mime, data) = read_file(&bytes, path)?;
        Some((mime.to_owned(), data))
    }

    /// Charge un plugin à l'essai (remplace le précédent). Il reste sur ce
    /// PC, n'est envoyé à personne, et s'enlève par `remove_test`.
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

/// Lecture d'une archive reçue pour une publication : vérifiée, et son
/// manifeste rendu pour remplir l'article (version, permissions).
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
