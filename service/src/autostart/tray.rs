//! Tray icon (`veldra --barre`) launched at session start.
//! Registered and removed together with the service's automatic startup,
//! but always at session level: it needs the desktop.

use std::io;
use std::path::{Path, PathBuf};

const ARG: &str = "--barre";

/// The graphical client is shipped next to `veldrad`.
fn app_exe(service: &Path) -> Option<PathBuf> {
    let name = if cfg!(windows) {
        "veldra.exe"
    } else {
        "veldra"
    };
    let path = service.parent()?.join(name);
    path.exists().then_some(path)
}

/// Without a graphical client next to the service, there is nothing to register.
pub fn install(service: &Path) -> io::Result<()> {
    match app_exe(service) {
        Some(app) => imp::install(&app),
        None => Ok(()),
    }
}

pub fn remove() -> io::Result<()> {
    imp::remove()
}

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};

    fn entry_path() -> io::Result<PathBuf> {
        let dir = dirs::config_dir()
            .ok_or_else(|| io::Error::other("dossier de configuration introuvable"))?;
        Ok(dir.join("autostart/veldra-barre.desktop"))
    }

    pub fn install(app: &Path) -> io::Result<()> {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Veldra Mesh (barre)\nExec=\"{}\" {}\nIcon=veldra-mesh\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            app.display(),
            super::ARG
        );
        let path = entry_path()?;
        fs::create_dir_all(path.parent().expect("path with parent"))?;
        fs::write(path, entry)
    }

    pub fn remove() -> io::Result<()> {
        let path = entry_path()?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::path::Path;

    use super::super::imp::RUN_KEY;

    const VALUE: &str = "Veldra barre";

    pub fn install(app: &Path) -> io::Result<()> {
        let command = format!("\"{}\" {}", app.display(), super::ARG);
        let ok = veldra_core::process::command("reg")
            .args([
                "add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &command, "/f",
            ])
            .status()?
            .success();
        if ok {
            Ok(())
        } else {
            Err(io::Error::other("inscription de l'icône impossible"))
        }
    }

    pub fn remove() -> io::Result<()> {
        let _ = veldra_core::process::command("reg")
            .args(["delete", RUN_KEY, "/v", VALUE, "/f"])
            .status();
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::super::imp::{agent_path, domain, launchctl, plist, translocated};

    const LABEL: &str = "org.veldra.barre";

    /// launchd agent launched at session start, without restart.
    pub fn install(app: &Path) -> io::Result<()> {
        if translocated(app) {
            return Ok(());
        }
        let path = agent_path(LABEL)?;
        fs::create_dir_all(path.parent().expect("path with parent"))?;
        fs::write(&path, plist(LABEL, app, super::ARG, false))
    }

    pub fn remove() -> io::Result<()> {
        let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
        let path = agent_path(LABEL)?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod imp {
    use std::io;
    use std::path::Path;

    pub fn install(_app: &Path) -> io::Result<()> {
        Ok(())
    }

    pub fn remove() -> io::Result<()> {
        Ok(())
    }
}
