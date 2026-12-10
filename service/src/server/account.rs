//! Account of the server's web page, PC side: the application gives it to the
//! service at each password login (and at each password
//! change); the service keeps it (`serveur-compte-web.json`, readable
//! by this account only) and sends it to the server, now and then whenever
//! the server has an older one (see `alertes`).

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
    // Same nickname and same key: nothing new for the server (a new salt
    // at each login is not a change).
    let raw = serde_json::to_vec(account).map_err(|e| e.to_string())?;
    fsutil::write_private(&path(), &raw).map_err(|e| e.to_string())?;
    push_soon();
    Ok(())
}

/// Does the server need the account? (`state`: relay state.)
pub fn outdated(state: &serde_json::Value) -> bool {
    if state["page_web"].is_null() {
        return false;
    }
    local().is_some_and(|a| state["compte_web"]["set_at"].as_u64() != Some(a.set_at))
}

/// Sends the account to the server, in the background.
pub fn push_soon() {
    let configured = super::load().is_some_and(|c| c.installed || c.kind == super::Kind::Direct);
    if !configured || PUSHING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        if let Some(account) = local() {
            match super::distant::push_account(&account) {
                Ok(()) => eprintln!("server web page: account sent"),
                Err(e) => eprintln!("server web page: account not sent: {e}"),
            }
        }
        PUSHING.store(false, Ordering::SeqCst);
    });
}
