//! Link with the background service `veldrad`.
//!
//! At client launch, if the service does not answer, it is asked to
//! install itself at PC startup and to start. After that it lives on its own: closing
//! the window does not stop it.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use veldra_core::local_api::{self, NetStatus};
use veldra_core::settings::Settings;

/// Minimum delay between two attempts to restart the service.
const RETRY_EVERY: Duration = Duration::from_secs(10);

/// Last restart attempt, shared by all calls to the service.
static LAST_ATTEMPT: Mutex<Option<Instant>> = Mutex::new(None);
/// `install` is run only once per application session.
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub struct ServiceLink;

impl ServiceLink {
    pub fn new() -> Self {
        Self
    }

    /// Network state; restarts the service if it no longer answers.
    pub fn status(&self) -> NetStatus {
        match local_api::fetch_status() {
            Ok(status) => status,
            // Service starting up: it already answers, we wait.
            Err(local_api::ClientError::Refused(m)) if m == local_api::STARTING => NetStatus {
                state: "redemarrage".into(),
                ..NetStatus::default()
            },
            // Reachable but overloaded: it is working, it is not stopped.
            Err(local_api::ClientError::Busy) => NetStatus {
                state: "occupe".into(),
                ..NetStatus::default()
            },
            Err(_) => {
                self.ensure_running();
                NetStatus {
                    state: "service_arrete".into(),
                    ..NetStatus::default()
                }
            }
        }
    }

    pub fn ensure_running(&self) {
        ensure_running();
    }
}

/// Restarts the service if it is really stopped (at most every 10 s).
/// Called at launch, by the network state and whenever a call fails.
///
/// Only a connection refusal counts: a service that is starting or is
/// busy already has its port open, and restarting it would make it restart
/// in a loop. `start` runs `veldrad run`, which stops right away if a service
/// is already running: never a restart of a live service.
pub fn ensure_running() {
    {
        let Ok(mut last) = LAST_ATTEMPT.lock() else {
            return;
        };
        if last.is_some_and(|t| t.elapsed() < RETRY_EVERY) {
            return;
        }
        *last = Some(Instant::now());
    }
    if !matches!(
        local_api::fetch_status(),
        Err(local_api::ClientError::Unreachable)
    ) {
        return;
    }
    // First launch with no automatic startup registered: `install`
    // registers it (if the user wants) and starts the service.
    let action = if Settings::load().start_with_pc && !INSTALLED.swap(true, Ordering::SeqCst) {
        "install"
    } else {
        "start"
    };
    if let Ok(mut child) = spawn(action) {
        // Awaited in a separate thread so as not to leave a zombie.
        std::thread::spawn(move || child.wait());
    }
}

/// Runs a `veldrad` command (install, start, disable...).
pub fn spawn(action: &str) -> std::io::Result<std::process::Child> {
    let exe = service_exe().ok_or_else(|| std::io::Error::other("veldrad introuvable"))?;
    veldra_core::process::command(exe)
        .arg(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// `veldrad` is shipped next to the executable of the client.
pub(crate) fn service_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "veldrad.exe"
    } else {
        "veldrad"
    };
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.exists().then_some(path)
}
