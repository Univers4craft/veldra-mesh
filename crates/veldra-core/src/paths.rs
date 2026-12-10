//! Locations of Veldra files, shared by the service and the client.
//!
//! Same folder as the one Tauri assigns to the application:
//! `~/.local/share/org.veldra.app` on Linux, `%APPDATA%\org.veldra.app`
//! on Windows.
//!
//! Portable version: when a `portable` file sits next to
//! the executable, all data goes into the `donnees` folder next to
//! it (USB stick, folder copied as is), and nothing in the Windows profile.

use std::path::PathBuf;
use std::sync::OnceLock;

pub const APP_ID: &str = "org.veldra.app";
/// File that enables portable mode, next to `veldra` and `veldrad`.
pub const PORTABLE_MARKER: &str = "portable";
/// Data folder in portable mode, next to the executable.
pub const PORTABLE_DATA: &str = "donnees";

/// Data folder of the portable version, or `None` if this is not one.
pub fn portable_dir() -> Option<PathBuf> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        let dir = exe.parent()?;
        dir.join(PORTABLE_MARKER)
            .is_file()
            .then(|| dir.join(PORTABLE_DATA))
    })
    .clone()
}

pub fn is_portable() -> bool {
    portable_dir().is_some()
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = portable_dir() {
        return dir;
    }
    // Never the shared temporary folder: another account on the PC could
    // create the folder in advance there and slip in a known token.
    dirs::data_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join(".local").join("share")))
        .unwrap_or_else(|| PathBuf::from("."))
        .join(APP_ID)
}

pub fn profiles_dir() -> PathBuf {
    data_dir().join("profiles")
}

pub fn api_token_file() -> PathBuf {
    data_dir().join("api-token")
}

pub fn remembered_file() -> PathBuf {
    data_dir().join("remembered")
}

pub fn interface_file() -> PathBuf {
    data_dir().join("interface.json")
}
