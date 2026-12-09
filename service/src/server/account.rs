//! Compte de la page web du serveur, côté PC : l'application le donne au
//! service à chaque connexion avec mot de passe (et à chaque changement de
//! mot de passe) ; le service le garde (`serveur-compte-web.json`, lisible
//! par ce compte seul) et l'envoie au serveur, maintenant puis chaque fois
//! que le serveur en a un plus ancien (voir `alertes`).

use std::sync::atomic::{AtomicBool, Ordering};

use veldra_core::web_account::WebAccount;
use veldra_core::{fsutil, paths};

const FILE: &str = "serveur-compte-web.json";
static PUSHING: AtomicBool = AtomicBool::new(false);

fn path() -> std::path::PathBuf {
    paths::data_dir().join(FILE)
}

pub fn local() -> Option<WebAccount> {
    let raw = std::fs::read(path()).ok()?;
    serde_json::from_slice::<WebAccount>(&raw)
        .ok()
        .filter(WebAccount::valid)
}

pub fn keep(account: &WebAccount) -> Result<(), String> {
    if !account.valid() {
        return Err("Compte invalide.".into());
    }
    // Même pseudo et même clé : rien de neuf pour le serveur (un nouveau sel
    // à chaque connexion n'est pas un changement).
    let raw = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    fsutil::write_private(&path(), &raw).map_err(|e| e.to_string())?;
    push_soon();
    Ok(())
}

/// Le serveur a-t-il besoin du compte ? (`state` : état du relais.)
pub fn outdated(state: &serde_json::Value) -> bool {
    if state["page_web"].is_null() {
        return false;
    }
    local().is_some_and(|a| state["compte_web"]["set_at"].as_u64() != Some(a.set_at))
}

/// Envoie le compte au serveur, en arrière-plan.
pub fn push_soon() {
    let configured = super::load().is_some_and(|c| c.installed || c.kind == super::Kind::Direct);
    if !configured || PUSHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        if let Some(account) = local() {
            match super::distant::push_account(&account) {
                Ok(()) => eprintln!("page web du serveur : compte envoyé"),
                Err(e) => eprintln!("page web du serveur : compte non envoyé : {e}"),
            }
        }
        PUSHING.store(false, Ordering::SeqCst);
    });
}
