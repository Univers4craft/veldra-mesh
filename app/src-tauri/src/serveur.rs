//! Relais vers les routes `/v1/serveur` du service (Réglages › Serveur).
//! Le mot de passe ou la clé SSH passe une seule fois, à l'enregistrement :
//! le service les range dans le trousseau.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{json, Value};
use tauri::State;
use tauri_plugin_dialog::DialogExt;
use veldra_core::cle_serveur::{self, ServerKeys};
use veldra_core::compte_web::{self, WebAccount};
use veldra_core::fsutil;

use crate::commands::{blocking, message, CommandResult, LOCKED};
use crate::proxy::{service, service_timeout};
use crate::state::AppState;

/// Le serveur est joint par SSH : on lui laisse le temps de répondre.
const REMOTE_TIMEOUT: Duration = Duration::from_secs(60);

#[tauri::command]
pub async fn serveur_get() -> CommandResult<Value> {
    service("GET", "/v1/serveur".into(), None).await
}

#[tauri::command]
pub async fn serveur_save(config: Value) -> CommandResult<Value> {
    service("PUT", "/v1/serveur".into(), Some(config)).await
}

#[tauri::command]
pub async fn serveur_delete(id: String) -> CommandResult<Value> {
    // Identifiant interne (« c1 »…) : rien d'autre ne passe dans le chemin.
    if id.is_empty() || id.len() > 16 || !id.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Connexion inconnue.".into());
    }
    service("DELETE", format!("/v1/serveur/connexions/{id}"), None).await
}

#[tauri::command]
pub async fn serveur_connect(id: String) -> CommandResult<Value> {
    remote("POST", "connecter", Some(json!({ "id": id }))).await
}

#[tauri::command]
pub async fn serveur_disconnect() -> CommandResult<Value> {
    service("POST", "/v1/serveur/deconnecter".into(), None).await
}

/// Ouvre les ports du relais dans le pare-feu du serveur (ufw, firewalld).
#[tauri::command]
pub async fn serveur_firewall(ports: Value) -> CommandResult<Value> {
    remote("POST", "pare-feu", Some(ports)).await
}

#[tauri::command]
pub async fn serveur_trust() -> CommandResult<Value> {
    remote("POST", "confiance", None).await
}

#[tauri::command]
pub async fn serveur_install() -> CommandResult<Value> {
    service("POST", "/v1/serveur/installer".into(), None).await
}

#[tauri::command]
pub async fn serveur_uninstall(with_data: bool) -> CommandResult<Value> {
    let body = json!({ "donnees": with_data });
    service("POST", "/v1/serveur/desinstaller".into(), Some(body)).await
}

#[tauri::command]
pub async fn serveur_job() -> CommandResult<Value> {
    service("GET", "/v1/serveur/tache".into(), None).await
}

#[tauri::command]
pub async fn serveur_state() -> CommandResult<Value> {
    remote("GET", "etat", None).await
}

#[tauri::command]
pub async fn serveur_config(config: Value) -> CommandResult<Value> {
    remote("PUT", "config", Some(config)).await
}

#[tauri::command]
pub async fn serveur_journal() -> CommandResult<Value> {
    remote("GET", "journal", None).await
}

#[tauri::command]
pub async fn serveur_action(action: String) -> CommandResult<Value> {
    remote("POST", "action", Some(json!({ "action": action }))).await
}

#[tauri::command]
pub async fn serveur_torznab(action: String) -> CommandResult<Value> {
    remote("POST", "torznab", Some(json!({ "action": action }))).await
}

/// Compte de la page web du serveur : même pseudo et même mot de passe que
/// l'application. Appelé après chaque connexion avec mot de passe et chaque
/// changement de mot de passe ; n'envoie rien de neuf si rien n'a changé
/// (même pseudo, même mot de passe), pour ne pas fermer les sessions
/// ouvertes sur la page web. Ne bloque jamais la connexion.
pub fn sync_web_account(pseudo: String, fingerprint: String, password: String) {
    tauri::async_runtime::spawn(async move {
        let current = service("GET", "/v1/serveur/compte".into(), None)
            .await
            .unwrap_or(Value::Null);
        let account = blocking(move || {
            let same = current["pseudo"].as_str() == Some(pseudo.as_str())
                && current["fingerprint"].as_str() == Some(fingerprint.as_str())
                && match (
                    current["salt"].as_str().and_then(|s| hex::decode(s).ok()),
                    current["iterations"].as_u64(),
                    current["check"].as_str(),
                ) {
                    (Some(salt), Some(iterations), Some(check)) => {
                        let key = compte_web::pbkdf2(password.as_bytes(), &salt, iterations as u32);
                        compte_web::proof(&key, "veldra-verification") == check
                    }
                    _ => false,
                };
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Ok::<_, String>((!same).then(|| WebAccount::new(&pseudo, &fingerprint, &password, now)))
        })
        .await;
        if let Ok(Some(account)) = account {
            if let Ok(value) = serde_json::to_value(&account) {
                let _ = service("PUT", "/v1/serveur/compte".into(), Some(value)).await;
            }
        }
    });
}

/// Page web du serveur : envoie le compte tout de suite (mot de passe du
/// compte vérifié d'abord), pour qui se connecte sans le retaper.
#[tauri::command]
pub async fn serveur_web_account(
    password: String,
    state: State<'_, AppState>,
) -> CommandResult<Value> {
    let (key, pseudo, fingerprint) = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        let s = guard.as_ref().ok_or("Vous n'êtes pas connecté.")?;
        (
            s.identity.public_key_hex(),
            s.pseudo.clone(),
            s.identity.fingerprint(),
        )
    };
    let store = Arc::clone(&state.store);
    let checked = password.clone();
    blocking(move || store.export(&key, &checked).map(|_| ()).map_err(message)).await?;
    let account = blocking(move || {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        Ok(WebAccount::new(&pseudo, &fingerprint, &password, now))
    })
    .await?;
    let value = serde_json::to_value(&account).map_err(|e| e.to_string())?;
    service("PUT", "/v1/serveur/compte".into(), Some(value)).await
}

/// Page web du serveur : l'allumer ou la couper, et choisir son accès
/// (`public`, `reseau`, `tunnel`).
#[tauri::command]
pub async fn serveur_web_page(active: bool, acces: String) -> CommandResult<Value> {
    remote(
        "PUT",
        "pageweb",
        Some(json!({ "active": active, "acces": acces })),
    )
    .await
}

/// Ouvre la page web du serveur dans le navigateur du système (par le
/// tunnel SSH si c'est l'accès choisi). Renvoie l'adresse ouverte.
#[tauri::command]
pub async fn serveur_web_open() -> CommandResult<Value> {
    let reply = remote("POST", "pageweb/ouvrir", None).await?;
    let url = reply["url"].as_str().unwrap_or_default().to_owned();
    if !web_page_url_ok(&url) {
        return Err("Adresse de la page web invalide.".into());
    }
    crate::system::open_in_browser(&url)?;
    Ok(json!({ "url": url }))
}

/// Seulement une adresse http(s) simple, sans espace ni caractère qui
/// pourrait passer pour une option.
fn web_page_url_ok(url: &str) -> bool {
    (url.starts_with("http://") || url.starts_with("https://"))
        && url.len() < 300
        && url
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"[]:./-_".contains(&b))
}

/// Jeton préparé pour le fichier d'installation d'un conteneur.
#[tauri::command]
pub async fn serveur_prepared_token() -> CommandResult<Value> {
    remote("GET", "jeton-prepare", None).await
}

/// Cherche les conteneurs Veldra Mesh du réseau local.
#[tauri::command]
pub async fn serveur_find() -> CommandResult<Value> {
    remote("POST", "trouver", None).await
}

/// Enregistre un conteneur trouvé (avec le jeton préparé).
#[tauri::command]
pub async fn serveur_adopt(host: String) -> CommandResult<Value> {
    remote("POST", "adopter", Some(json!({ "host": host }))).await
}

/// Enregistre un fichier d'installation (docker-compose.yml, modèle
/// Unraid…) là où l'utilisateur le choisit. Rien si la fenêtre est fermée.
#[tauri::command]
pub async fn serveur_save_text(
    name: String,
    content: String,
    app: tauri::AppHandle,
) -> CommandResult<Option<String>> {
    blocking(move || {
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(&name)
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        // Le fichier porte le jeton du conteneur : lisible par ce compte seul.
        fsutil::write_private(&target, content.as_bytes())
            .map_err(|_| "Impossible d'écrire le fichier.".to_owned())?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

/// Alertes du serveur (hors ligne, disque presque plein, mises à jour).
#[tauri::command]
pub async fn serveur_alerts() -> CommandResult<Value> {
    service("GET", "/v1/serveur/alertes".into(), None).await
}

#[tauri::command]
pub async fn serveur_alerts_save(prefs: Value) -> CommandResult<Value> {
    service("PUT", "/v1/serveur/alertes".into(), Some(prefs)).await
}

/// Clé du serveur : empreinte et date de la copie gardée sur ce PC.
#[tauri::command]
pub async fn serveur_key_info() -> CommandResult<Value> {
    service("GET", "/v1/serveur/cle".into(), None).await
}

/// Sauvegarde la clé du serveur dans un fichier `.veldra-serveur`, chiffré
/// par le mot de passe du compte (vérifié d'abord). Renvoie le chemin, ou
/// rien si l'utilisateur a fermé la fenêtre d'enregistrement.
#[tauri::command]
pub async fn serveur_key_save(
    password: String,
    app: tauri::AppHandle,
    state: State<'_, AppState>,
) -> CommandResult<Option<String>> {
    let key = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        guard
            .as_ref()
            .ok_or("Vous n'êtes pas connecté.")?
            .identity
            .public_key_hex()
    };
    let store = Arc::clone(&state.store);
    {
        let (key, password) = (key.clone(), password.clone());
        // Le mot de passe du compte confirme que c'est bien son titulaire.
        blocking(move || store.export(&key, &password).map(|_| ()).map_err(message)).await?;
    }
    let value =
        service_timeout("POST", "/v1/serveur/cle/lire".into(), None, REMOTE_TIMEOUT).await?;
    let keys: ServerKeys =
        serde_json::from_value(value).map_err(|_| "Réponse illisible.".to_owned())?;
    blocking(move || {
        let sealed =
            cle_serveur::seal(&keys, &password, Default::default()).map_err(|e| e.to_string())?;
        let host: String = keys
            .host
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let name = format!("veldra-serveur-{host}.{}", cle_serveur::EXTENSION);
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(name)
            .add_filter("Veldra Mesh", &[cle_serveur::EXTENSION])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(None);
        };
        let target = if target
            .extension()
            .is_some_and(|e| e == cle_serveur::EXTENSION)
        {
            target
        } else {
            let mut name = target.into_os_string();
            name.push(format!(".{}", cle_serveur::EXTENSION));
            name.into()
        };
        fsutil::write_private(&target, &sealed)
            .map_err(|_| "Impossible d'écrire le fichier de sauvegarde.".to_owned())?;
        Ok(Some(target.to_string_lossy().into_owned()))
    })
    .await
}

/// Remet la clé sur le serveur : depuis un fichier `.veldra-serveur` choisi
/// (avec son mot de passe), ou depuis la copie de ce PC (`copy`). Renvoie
/// rien si l'utilisateur a fermé la fenêtre de choix.
#[tauri::command]
pub async fn serveur_key_restore(
    password: String,
    copy: bool,
    app: tauri::AppHandle,
) -> CommandResult<Option<Value>> {
    let body = if copy {
        json!({ "copie": true })
    } else {
        let keys = blocking(move || {
            let Some(path) = app
                .dialog()
                .file()
                .add_filter("Veldra Mesh", &[cle_serveur::EXTENSION])
                .blocking_pick_file()
                .and_then(|p| p.into_path().ok())
            else {
                return Ok(None);
            };
            let raw = std::fs::read(&path).map_err(|_| "Fichier illisible.".to_owned())?;
            cle_serveur::open(&raw, &password)
                .map(Some)
                .map_err(|e| e.to_string())
        })
        .await?;
        let Some(keys) = keys else { return Ok(None) };
        serde_json::to_value(keys).map_err(|e| e.to_string())?
    };
    service_timeout("PUT", "/v1/serveur/cle".into(), Some(body), REMOTE_TIMEOUT)
        .await
        .map(Some)
}

async fn remote(method: &'static str, route: &str, body: Option<Value>) -> CommandResult<Value> {
    service_timeout(method, format!("/v1/serveur/{route}"), body, REMOTE_TIMEOUT).await
}

#[cfg(test)]
mod tests {
    use super::web_page_url_ok;

    #[test]
    fn adresses_de_la_page_web() {
        assert!(web_page_url_ok("https://51.38.1.2:47821/"));
        assert!(web_page_url_ok("http://localhost:47821/"));
        assert!(web_page_url_ok("http://[fd00::1]:47821/"));
        assert!(!web_page_url_ok("file:///etc/passwd"));
        assert!(!web_page_url_ok("https://a b"));
        assert!(!web_page_url_ok("https://a/?x=1&y=2"));
    }
}
