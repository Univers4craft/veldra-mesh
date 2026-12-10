//! Authentication commands called by the interface. They only orchestrate:
//! the rules live in `veldra-core`. Argon2id and the keychain
//! are slow or blocking by design, hence `spawn_blocking`.

use std::sync::Arc;

use serde::Serialize;
use tauri::State;
use veldra_core::local_api::NetStatus;
use veldra_core::{ProfileError, ProfileSummary, Session};

use crate::state::AppState;

#[derive(Serialize)]
pub struct SessionInfo {
    pseudo: String,
    fingerprint: String,
    /// Set if "Remember me" could not be saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    remember_error: Option<String>,
}

impl From<&Session> for SessionInfo {
    fn from(s: &Session) -> Self {
        Self {
            pseudo: s.pseudo.clone(),
            fingerprint: s.identity.fingerprint(),
            remember_error: None,
        }
    }
}

#[derive(Serialize)]
pub struct AuthState {
    session: Option<SessionInfo>,
    profiles: Vec<ProfileSummary>,
}

pub type CommandResult<T> = Result<T, String>;

pub fn message(e: ProfileError) -> String {
    e.to_string()
}

pub const LOCKED: &str = "État verrouillé.";

/// Runs blocking work off the interface thread.
pub async fn blocking<T: Send + 'static>(
    job: impl FnOnce() -> CommandResult<T> + Send + 'static,
) -> CommandResult<T> {
    tauri::async_runtime::spawn_blocking(job)
        .await
        .map_err(|_| "Erreur interne.".to_owned())?
}

/// Open session, or remembered session ("Remember me") reopened.
#[tauri::command]
pub async fn auth_state(state: State<'_, AppState>) -> CommandResult<AuthState> {
    let has_session = state.session.lock().map_err(|_| LOCKED)?.is_some();
    if !has_session && state.remembered.is_set() {
        let (store, secrets, remembered) = (
            Arc::clone(&state.store),
            Arc::clone(&state.secrets),
            Arc::clone(&state.remembered),
        );
        let restored = blocking(move || Ok(remembered.restore(&store, secrets.as_ref()))).await?;
        if let Some(session) = restored {
            reserve_pseudo(&session);
            *state.session.lock().map_err(|_| LOCKED)? = Some(session);
        }
    }
    let session = state.session.lock().map_err(|_| LOCKED)?;
    Ok(AuthState {
        session: session.as_ref().map(SessionInfo::from),
        profiles: state.store.list().map_err(message)?,
    })
}

#[tauri::command]
pub fn check_pseudo(pseudo: String, state: State<'_, AppState>) -> CommandResult<()> {
    state
        .store
        .check_pseudo(pseudo.trim(), state.registry.as_ref())
        .map_err(message)
}

#[tauri::command]
pub async fn register(
    pseudo: String,
    password: String,
    accept_terms: bool,
    state: State<'_, AppState>,
) -> CommandResult<SessionInfo> {
    if !accept_terms {
        return Err("Il faut cocher la case pour créer un compte.".into());
    }
    let store = Arc::clone(&state.store);
    let registry = Arc::clone(&state.registry);
    let typed = password.clone();
    let session = blocking(move || {
        store
            .register(&pseudo, &password, registry.as_ref())
            .map_err(message)
    })
    .await?;
    let info = open_session(&state, session, false).await?;
    crate::server::sync_web_account(info.pseudo.clone(), info.fingerprint.clone(), typed);
    Ok(info)
}

#[tauri::command]
pub async fn login(
    pseudo: String,
    password: String,
    remember: bool,
    state: State<'_, AppState>,
) -> CommandResult<SessionInfo> {
    let store = Arc::clone(&state.store);
    let typed = password.clone();
    let session = blocking(move || store.login(&pseudo, &password).map_err(message)).await?;
    let info = open_session(&state, session, remember).await?;
    crate::server::sync_web_account(info.pseudo.clone(), info.fingerprint.clone(), typed);
    Ok(info)
}

/// Logging out also forgets the remembered session.
#[tauri::command]
pub async fn logout(state: State<'_, AppState>) -> CommandResult<()> {
    // Others see right away that we are gone; mail
    // keeps arriving in the mailbox.
    let _ = crate::messaging::messaging_heartbeat(false, state.clone()).await;
    *state.session.lock().map_err(|_| LOCKED)? = None;
    let (secrets, remembered) = (Arc::clone(&state.secrets), Arc::clone(&state.remembered));
    blocking(move || {
        remembered
            .forget(secrets.as_ref())
            .map_err(|e| e.to_string())
    })
    .await
}

#[tauri::command]
pub async fn network_status(state: State<'_, AppState>) -> CommandResult<NetStatus> {
    Ok(state.service.status())
}

/// Installs the session; if requested, entrusts it to the system keychain.
/// An unavailable keychain does not prevent login.
pub async fn open_session(
    state: &State<'_, AppState>,
    session: Session,
    remember: bool,
) -> CommandResult<SessionInfo> {
    let mut info = SessionInfo::from(&session);
    reserve_pseudo(&session);
    if remember {
        info.remember_error = remember_session(state, &session).await.err();
    }
    *state.session.lock().map_err(|_| LOCKED)? = Some(session);
    Ok(info)
}

/// Gives the service back the username reservation at each session
/// opening: accounts created before network reservation, or when
/// the service was absent, are thus protected too.
fn reserve_pseudo(session: &Session) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let claim = veldra_core::Claim::new(
        &veldra_core::pseudo::normalize(&session.pseudo),
        &session.identity,
        now,
    );
    std::thread::spawn(move || {
        let _ = veldra_core::registry::send_claim(&claim);
    });
}

pub async fn remember_session(state: &State<'_, AppState>, session: &Session) -> CommandResult<()> {
    remember_key(state, session.identity.public_key_hex(), session.secret()).await
}

pub async fn remember_key(
    state: &State<'_, AppState>,
    public_key: String,
    secret: zeroize::Zeroizing<[u8; 32]>,
) -> CommandResult<()> {
    let (secrets, remembered) = (Arc::clone(&state.secrets), Arc::clone(&state.remembered));
    blocking(move || {
        remembered
            .remember_key(&public_key, &secret, secrets.as_ref())
            .map_err(|e| e.to_string())
    })
    .await
}
