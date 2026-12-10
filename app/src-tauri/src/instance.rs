//! A single tray icon, and a window that can be brought to the front.
//!
//! Each role takes a local port (127.0.0.1 only): the system releases it
//! by itself at the end of the process, even after a crash, which a lock
//! file does not. The window listens on its own: a connection brings it
//! back to the foreground (nothing is read or written).

use std::net::{Ipv4Addr, SocketAddrV4, TcpListener, TcpStream};
use std::time::Duration;

use tauri::Manager;

/// Taken by the tray icon as long as it runs.
pub const TRAY_PORT: u16 = 47_816;
/// Taken by the main window as long as it is open.
const WINDOW_PORT: u16 = 47_817;

fn local(port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
}

/// Takes the port of this role; `None` if it is already taken.
pub fn claim(port: u16) -> Option<TcpListener> {
    TcpListener::bind(local(port)).ok()
}

/// Set by `app_restart` for the new window: the old one still
/// holds its port for a moment, it must not give up its place.
pub const RESTARTING: &str = "VELDRA_RELANCE";

/// Window startup: true if another window is already open and
/// has just been brought to the front (this process then only has to stop).
pub fn already_open() -> bool {
    if std::env::var_os(RESTARTING).is_some() {
        std::env::remove_var(RESTARTING);
        return false;
    }
    focus_window()
}

/// Asks the open window to come to the front. False if none answers.
pub fn focus_window() -> bool {
    TcpStream::connect_timeout(&local(WINDOW_PORT).into(), Duration::from_millis(300)).is_ok()
}

/// True if the main window is open, without bringing it to the front: its
/// port is taken.
pub fn window_open() -> bool {
    claim(WINDOW_PORT).is_none()
}

/// Window side: each connection on its port brings it to the foreground.
/// Port already taken (another window, other software): nothing, without bother.
pub fn serve_focus(app: tauri::AppHandle) {
    std::thread::spawn(move || {
        // After a restart, the old window releases its port a bit later.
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
