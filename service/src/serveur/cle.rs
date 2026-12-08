//! Copie de la clé du serveur gardée sur ce PC (Réglages › Serveur › Clé
//! du serveur). Rafraîchie au plus une fois par jour quand l'état du
//! serveur est lu, dans un fichier lisible par ce compte seul, à côté des
//! clés de ce PC (`serveur-cle.json`) : aussi protégée qu'elles.

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::json;
use veldra_core::cle_serveur::ServerKeys;
use veldra_core::{fsutil, paths};

const FILE: &str = "serveur-cle.json";
const EVERY: u64 = 24 * 3600;
static RUNNING: AtomicBool = AtomicBool::new(false);

fn path() -> std::path::PathBuf {
    paths::data_dir().join(FILE)
}

fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// La copie gardée sur ce PC, si elle est lisible.
pub fn copy() -> Option<ServerKeys> {
    let raw = std::fs::read(path()).ok()?;
    serde_json::from_slice::<ServerKeys>(&raw)
        .ok()?
        .checked()
        .ok()
}

pub fn keep_copy(keys: &ServerKeys) {
    match serde_json::to_vec(keys) {
        Ok(raw) => {
            if let Err(e) = fsutil::write_private(&path(), &raw) {
                eprintln!("clé du serveur : copie non gardée : {e}");
            }
        }
        Err(e) => eprintln!("clé du serveur : {e}"),
    }
}

/// Empreinte et date de la copie de ce PC.
pub fn info() -> serde_json::Value {
    match copy() {
        Some(k) => json!({
            "copie": true,
            "fingerprint": k.fingerprint,
            "created_at": k.created_at,
            "host": k.host,
        }),
        None => json!({ "copie": false }),
    }
}

/// Rafraîchit la copie en arrière-plan si elle a plus d'un jour.
pub fn refresh_copy_soon() {
    let fresh = copy().is_some_and(|k| now().saturating_sub(k.created_at) < EVERY);
    if fresh || RUNNING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        match super::distant::export_keys() {
            Ok(keys) => keep_copy(&keys),
            Err(e) => eprintln!("clé du serveur : copie impossible : {e}"),
        }
        RUNNING.store(false, Ordering::SeqCst);
    });
}
