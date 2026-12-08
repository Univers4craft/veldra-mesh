//! Réglages du compte : pseudo, mot de passe, mémorisation, suppression.

use std::sync::Arc;

use serde::Serialize;
use tauri::State;

use crate::commands::{blocking, message, remember_key, CommandResult, SessionInfo, LOCKED};
use crate::state::AppState;

#[derive(Serialize)]
pub struct AccountInfo {
    pseudo: String,
    fingerprint: String,
    public_key: String,
    remembered: bool,
}

fn public_key(state: &State<'_, AppState>) -> CommandResult<String> {
    state
        .session
        .lock()
        .map_err(|_| LOCKED)?
        .as_ref()
        .map(|s| s.identity.public_key_hex())
        .ok_or_else(|| "Vous n'êtes pas connecté.".to_owned())
}

#[tauri::command]
pub fn account_info(state: State<'_, AppState>) -> CommandResult<AccountInfo> {
    let session = state.session.lock().map_err(|_| LOCKED)?;
    let s = session.as_ref().ok_or("Vous n'êtes pas connecté.")?;
    Ok(AccountInfo {
        pseudo: s.pseudo.clone(),
        fingerprint: s.identity.fingerprint(),
        public_key: s.identity.public_key_hex(),
        remembered: state.remembered.is_set(),
    })
}

#[tauri::command]
pub async fn rename_pseudo(
    new_pseudo: String,
    password: String,
    state: State<'_, AppState>,
) -> CommandResult<SessionInfo> {
    let key = public_key(&state)?;
    let (store, registry) = (Arc::clone(&state.store), Arc::clone(&state.registry));
    let session = blocking(move || {
        store
            .rename(&key, &new_pseudo, &password, registry.as_ref())
            .map_err(message)
    })
    .await?;
    let info = SessionInfo::from(&session);
    *state.session.lock().map_err(|_| LOCKED)? = Some(session);
    Ok(info)
}

#[tauri::command]
pub async fn change_password(
    current: String,
    new_password: String,
    state: State<'_, AppState>,
) -> CommandResult<()> {
    let key = public_key(&state)?;
    let who = {
        let guard = state.session.lock().map_err(|_| LOCKED)?;
        guard
            .as_ref()
            .map(|s| (s.pseudo.clone(), s.identity.fingerprint()))
    };
    let store = Arc::clone(&state.store);
    let typed = new_password.clone();
    blocking(move || {
        store
            .change_password(&key, &current, &new_password)
            .map_err(message)
    })
    .await?;
    if let Some((pseudo, fingerprint)) = who {
        crate::serveur::sync_web_account(pseudo, fingerprint, typed);
    }
    Ok(())
}

#[tauri::command]
pub async fn set_remember(enabled: bool, state: State<'_, AppState>) -> CommandResult<()> {
    if enabled {
        let (key, secret) = {
            let guard = state.session.lock().map_err(|_| LOCKED)?;
            let s = guard.as_ref().ok_or("Vous n'êtes pas connecté.")?;
            (s.identity.public_key_hex(), s.secret())
        };
        remember_key(&state, key, secret).await
    } else {
        let (secrets, remembered) = (Arc::clone(&state.secrets), Arc::clone(&state.remembered));
        blocking(move || {
            remembered
                .forget(secrets.as_ref())
                .map_err(|e| e.to_string())
        })
        .await
    }
}

/// Supprime le compte de ce PC, puis ferme la session.
#[tauri::command]
pub async fn delete_account(password: String, state: State<'_, AppState>) -> CommandResult<()> {
    let key = public_key(&state)?;
    let (store, secrets, remembered) = (
        Arc::clone(&state.store),
        Arc::clone(&state.secrets),
        Arc::clone(&state.remembered),
    );
    blocking(move || {
        store.delete(&key, &password).map_err(message)?;
        let _ = remembered.forget(secrets.as_ref());
        Ok(())
    })
    .await?;
    *state.session.lock().map_err(|_| LOCKED)? = None;
    Ok(())
}
