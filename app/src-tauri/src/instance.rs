//! Une seule icône de la barre, et une fenêtre qu'on peut ramener devant.
//!
//! Chaque rôle prend un port local (127.0.0.1 seulement) : le système le
//! libère seul à la fin du processus, même après un plantage, ce que ne fait
//! pas un fichier verrou. La fenêtre écoute sur le sien : une connexion la
//! ramène au premier plan (rien n'est lu ni écrit).

use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;

use tauri::Manager;

/// Pris par l'icône de la barre tant qu'elle tourne.
pub const TRAY_PORT: u16 = 47_816;
/// Pris par la fenêtre principale tant qu'elle est ouverte.
const WINDOW_PORT: u16 = 47_817;

fn local(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
}

/// Prend le port de ce rôle ; `None` s'il est déjà pris.
pub fn claim(port: u16) -> Option<TcpListener> {
    TcpListener::bind(local(port)).ok()
}

/// Posée par `app_restart` pour la nouvelle fenêtre : l'ancienne tient
/// encore son port un instant, il ne faut pas lui céder la place.
pub const RESTARTING: &str = "VELDRA_RELANCE";

/// Démarrage de la fenêtre : vrai si une autre fenêtre est déjà ouverte et
/// vient d'être ramenée devant (ce processus n'a plus qu'à s'arrêter).
pub fn already_open() -> bool {
    if std::env::var_os(RESTARTING).is_some() {
        std::env::remove_var(RESTARTING);
        return false;
    }
    focus_window()
}

/// Demande à la fenêtre ouverte de passer devant. Faux si aucune ne répond.
pub fn focus_window() -> bool {
    TcpStream::connect_timeout(&local(WINDOW_PORT).into(), Duration::from_millis(300)).is_ok()
}

/// Vrai si la fenêtre principale est ouverte, sans la ramener devant : son
/// port est pris.
pub fn window_open() -> bool {
    claim(WINDOW_PORT).is_none()
}

/// Côté fenêtre : chaque connexion sur son port la ramène au premier plan.
/// Port déjà pris (autre fenêtre, autre logiciel) : rien, sans gêner.
pub fn serve_focus(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        // Après une relance, l'ancienne fenêtre libère son port un peu après.
        let mut tries = 0;
        let listener = loop {
            match claim(WINDOW_PORT) {
                Some(l) => break l,
                None if tries < 20 => {
                    tries += 1;
                    std::thread::sleep(Duration::from_millis(250));
                }
                None => return,
            }
        };
        for stream in listener.incoming() {
            drop(stream);
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
        }
    });
}
