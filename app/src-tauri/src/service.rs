//! Lien avec le service d'arrière-plan `veldrad`.
//!
//! Au lancement du client, si le service ne répond pas, on lui demande de
//! s'installer au démarrage du PC et de démarrer. Ensuite il vit seul : fermer
//! la fenêtre ne l'arrête pas.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use veldra_core::local_api::{self, NetStatus};
use veldra_core::settings::Settings;

/// Délai minimal entre deux tentatives de relance du service.
const RETRY_EVERY: Duration = Duration::from_secs(10);

/// Dernière tentative de relance, partagée par tous les appels au service.
static LAST_ATTEMPT: Mutex<Option<Instant>> = Mutex::new(None);
/// `install` n'est lancé qu'une fois par session de l'application.
static INSTALLED: AtomicBool = AtomicBool::new(false);

pub struct ServiceLink;

impl ServiceLink {
    pub fn new() -> Self {
        Self
    }

    /// État du réseau ; relance le service s'il ne répond plus.
    pub fn status(&self) -> NetStatus {
        match local_api::fetch_status() {
            Ok(status) => status,
            // Service en train de démarrer : il répond déjà, on patiente.
            Err(local_api::ClientError::Refused(m)) if m == local_api::STARTING => NetStatus {
                state: "redemarrage".into(),
                ..NetStatus::default()
            },
            // Joignable mais débordé : il travaille, il n'est pas arrêté.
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

/// Relance le service s'il est vraiment arrêté (au plus toutes les 10 s).
/// Appelé au lancement, par l'état du réseau et dès qu'un appel échoue.
///
/// Seul un refus de connexion compte : un service qui démarre ou qui est
/// occupé a déjà son port ouvert, et le relancer le ferait redémarrer en
/// boucle. `start` lance `veldrad run`, qui s'arrête aussitôt si un service
/// tourne déjà : jamais de redémarrage d'un service vivant.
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
    // Premier lancement sans démarrage automatique inscrit : `install`
    // l'inscrit (si l'utilisateur le veut) et lance le service.
    let action = if Settings::load().start_with_pc && !INSTALLED.swap(true, Ordering::SeqCst) {
        "install"
    } else {
        "start"
    };
    if let Ok(mut child) = spawn(action) {
        // Attendu dans un fil à part pour ne pas laisser de zombie.
        std::thread::spawn(move || child.wait());
    }
}

/// Lance une commande de `veldrad` (install, start, disable…).
pub fn spawn(action: &str) -> std::io::Result<std::process::Child> {
    let exe = service_exe().ok_or_else(|| std::io::Error::other("veldrad introuvable"))?;
    veldra_core::process::command(exe)
        .arg(action)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
}

/// `veldrad` est livré à côté de l'exécutable du client.
pub(crate) fn service_exe() -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "veldrad.exe"
    } else {
        "veldrad"
    };
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.exists().then_some(path)
}
