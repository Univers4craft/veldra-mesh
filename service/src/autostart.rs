//! Automatic startup of the service, without administrator rights.
//!
//! - Linux: user systemd service, restarted if it stops, and
//!   started with the PC thanks to "lingering" (otherwise at session start).
//!   Without systemd: desktop autostart file (XDG).
//! - Windows: "Run" entry of the user's registry, launched at each
//!   session start; the client restarts the service if it no longer answers.
//! - macOS: user launchd agent (~/Library/LaunchAgents), launched at
//!   session start and restarted if it stops.
//!
//! The tray icon (`veldra --barre`) is registered and removed with it.

use std::io;
use std::path::Path;

mod tray;

#[cfg(target_os = "linux")]
mod imp {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::Stdio;

    const UNIT: &str = "veldrad.service";

    fn unit_path() -> io::Result<PathBuf> {
        let dir = dirs::config_dir()
            .ok_or_else(|| io::Error::other("dossier de configuration introuvable"))?;
        Ok(dir.join("systemd/user").join(UNIT))
    }

    fn systemctl(args: &[&str]) -> io::Result<()> {
        let ok = veldra_core::process::command("systemctl")
            .arg("--user")
            .args(args)
            .status()?
            .success();
        if ok {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "systemctl --user {} a échoué",
                args.join(" ")
            )))
        }
    }

    fn install_systemd(exe: &Path) -> io::Result<()> {
        let unit = format!(
            "[Unit]\nDescription=Veldra, service de partage pair-à-pair\nAfter=network-online.target\n\n\
             [Service]\nExecStart=\"{}\" run\nRestart=always\nRestartSec=5\nNice=5\n\n\
             [Install]\nWantedBy=default.target\n",
            exe.display()
        );
        let path = unit_path()?;
        fs::create_dir_all(path.parent().expect("path with parent"))?;
        fs::write(&path, unit)?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", UNIT])?;
        systemctl(&["restart", UNIT])?;
        // Startup with the PC, before any session start. Refused on
        // some systems: the service will then start at login.
        if let Ok(user) = std::env::var("USER") {
            let _ = veldra_core::process::command("loginctl")
                .args(["enable-linger", &user])
                .status();
        }
        Ok(())
    }

    fn desktop_path() -> io::Result<PathBuf> {
        let dir = dirs::config_dir()
            .ok_or_else(|| io::Error::other("dossier de configuration introuvable"))?;
        Ok(dir.join("autostart/veldrad.desktop"))
    }

    /// Fallback without systemd: launch at session start by the desktop.
    fn install_desktop(exe: &Path) -> io::Result<()> {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Veldra (service)\nExec=\"{}\" run\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        let path = desktop_path()?;
        fs::create_dir_all(path.parent().expect("path with parent"))?;
        fs::write(path, entry)?;
        veldra_core::process::command(exe)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }

    pub fn install(exe: &Path) -> io::Result<()> {
        install_systemd(exe).or_else(|_| install_desktop(exe))
    }

    /// Removes the automatic startup without stopping the running service.
    pub fn disable() -> io::Result<()> {
        let _ = systemctl(&["disable", UNIT]);
        let desktop = desktop_path()?;
        if desktop.exists() {
            fs::remove_file(desktop)?;
        }
        Ok(())
    }

    /// Starts the service. Registered in systemd, systemd launches it:
    /// an instance launched alongside would take its ports, and the
    /// systemd service would fail in a loop ("Address already in use").
    pub fn start(exe: &Path) -> io::Result<()> {
        if unit_path().is_ok_and(|p| p.exists()) {
            let _ = systemctl(&["reset-failed", UNIT]);
            if systemctl(&["start", UNIT]).is_ok() {
                return Ok(());
            }
        }
        veldra_core::process::command(exe)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }

    /// The service tracked by systemd is stopped there, otherwise systemd restarts it.
    pub fn stop() {
        let _ = systemctl(&["stop", UNIT]);
    }

    pub fn uninstall() -> io::Result<()> {
        let _ = systemctl(&["disable", "--now", UNIT]);
        for path in [unit_path()?, desktop_path()?] {
            if path.exists() {
                fs::remove_file(path)?;
            }
        }
        let _ = systemctl(&["daemon-reload"]);
        Ok(())
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::os::windows::process::CommandExt;
    use std::path::Path;
    use std::process::Stdio;

    pub(super) use veldra_core::process::CREATE_NO_WINDOW;

    pub(super) const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
    const VALUE: &str = "Veldra";
    const DETACHED_PROCESS: u32 = 0x0000_0008;

    pub fn install(exe: &Path) -> io::Result<()> {
        let command = format!("\"{}\" run", exe.display());
        let ok = veldra_core::process::command("reg")
            .args([
                "add", RUN_KEY, "/v", VALUE, "/t", "REG_SZ", "/d", &command, "/f",
            ])
            .status()?
            .success();
        if !ok {
            return Err(io::Error::other(
                "inscription au démarrage de Windows impossible",
            ));
        }
        start(exe)
    }

    pub fn start(exe: &Path) -> io::Result<()> {
        veldra_core::process::command(exe)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(DETACHED_PROCESS | CREATE_NO_WINDOW)
            .spawn()
            .map(|_| ())
    }

    pub fn disable() -> io::Result<()> {
        uninstall()
    }

    pub fn stop() {}

    pub fn uninstall() -> io::Result<()> {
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
    use std::path::{Path, PathBuf};
    use std::process::Stdio;

    pub(super) const LABEL: &str = "org.veldra.veldrad";

    /// ~/Library/LaunchAgents/<label>.plist
    pub(super) fn agent_path(label: &str) -> io::Result<PathBuf> {
        let home =
            dirs::home_dir().ok_or_else(|| io::Error::other("dossier personnel introuvable"))?;
        Ok(home
            .join("Library/LaunchAgents")
            .join(format!("{label}.plist")))
    }

    /// launchd domain of the user's session ("gui/501").
    pub(super) fn domain() -> String {
        // SAFETY: getuid cannot fail.
        format!("gui/{}", unsafe { libc::getuid() })
    }

    pub(super) fn launchctl(args: &[&str]) -> io::Result<()> {
        let ok = veldra_core::process::command("launchctl")
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success();
        if ok {
            Ok(())
        } else {
            Err(io::Error::other(format!(
                "launchctl {} a échoué",
                args.join(" ")
            )))
        }
    }

    /// XML text escaped for a plist.
    pub(super) fn xml(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }

    /// An application opened without having been dragged into Applications
    /// runs from a temporary copy ("App Translocation") that
    /// disappears at restart: nothing is registered there.
    pub(super) fn translocated(exe: &Path) -> bool {
        exe.to_string_lossy().contains("/AppTranslocation/")
    }

    pub(super) fn plist(label: &str, exe: &Path, arg: &str, keep_alive: bool) -> String {
        let keep = if keep_alive {
            // No "Background" ProcessType: macOS then throttles the
            // CPU and the disk, too much for a torrent engine.
            "\t<key>KeepAlive</key>\n\t<true/>\n\t<key>ThrottleInterval</key>\n\t<integer>5</integer>\n"
        } else {
            "\t<key>ProcessType</key>\n\t<string>Interactive</string>\n"
        };
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n<dict>\n\
             \t<key>Label</key>\n\t<string>{label}</string>\n\
             \t<key>ProgramArguments</key>\n\t<array>\n\t\t<string>{}</string>\n\t\t<string>{arg}</string>\n\t</array>\n\
             \t<key>RunAtLoad</key>\n\t<true/>\n\
             {keep}\
             </dict>\n</plist>\n",
            xml(&exe.to_string_lossy())
        )
    }

    /// Reloads the agent: launchd does not re-read an already loaded plist.
    /// `bootout` returns before the old agent is gone: the
    /// `bootstrap` that follows is retried for a few seconds.
    pub(super) fn load(label: &str, path: &Path) -> io::Result<()> {
        let _ = launchctl(&["bootout", &format!("{}/{label}", domain())]);
        let mut last = Ok(());
        for _ in 0..20 {
            last = launchctl(&["bootstrap", &domain(), &path.to_string_lossy()]);
            if last.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        last
    }

    pub fn install(exe: &Path) -> io::Result<()> {
        if translocated(exe) {
            return Err(io::Error::other(
                "glissez Veldra Mesh dans le dossier Applications avant de l'activer au démarrage",
            ));
        }
        let path = agent_path(LABEL)?;
        fs::create_dir_all(path.parent().expect("path with parent"))?;
        fs::write(&path, plist(LABEL, exe, "run", true))?;
        // launchd starts the service right away (RunAtLoad).
        load(LABEL, &path)
    }

    /// Removes the automatic startup without stopping the running service:
    /// the plist disappears, the already loaded agent continues until
    /// session close.
    pub fn disable() -> io::Result<()> {
        let path = agent_path(LABEL)?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Starts the service. Registered in launchd, launchd launches it:
    /// an instance launched alongside would take its ports.
    pub fn start(exe: &Path) -> io::Result<()> {
        if let Ok(path) = agent_path(LABEL) {
            if path.exists() {
                let target = format!("{}/{LABEL}", domain());
                // Agent stopped by `stop` (bootout): we reload it.
                let _ = launchctl(&["bootstrap", &domain(), &path.to_string_lossy()]);
                if launchctl(&["kickstart", &target]).is_ok() {
                    return Ok(());
                }
            }
        }
        veldra_core::process::command(exe)
            .arg("run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
    }

    /// The agent tracked by launchd is unloaded, otherwise launchd restarts it.
    pub fn stop() {
        let _ = launchctl(&["bootout", &format!("{}/{LABEL}", domain())]);
    }

    pub fn uninstall() -> io::Result<()> {
        stop();
        disable()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn plist_escapes_the_path() {
            let p = plist(
                LABEL,
                Path::new("/Applications/A & B.app/Contents/MacOS/veldrad"),
                "run",
                true,
            );
            assert!(
                p.contains("<string>/Applications/A &amp; B.app/Contents/MacOS/veldrad</string>")
            );
            assert!(p.contains("<key>KeepAlive</key>"));
            assert!(translocated(Path::new("/private/var/folders/x/AppTranslocation/y/d/Veldra Mesh.app/Contents/MacOS/veldrad")));
        }
    }
}

#[cfg(not(any(target_os = "linux", windows, target_os = "macos")))]
mod imp {
    use std::io;
    use std::path::Path;

    pub fn install(_exe: &Path) -> io::Result<()> {
        Err(io::Error::other(
            "démarrage automatique non pris en charge sur ce système",
        ))
    }

    pub fn uninstall() -> io::Result<()> {
        Ok(())
    }

    pub fn disable() -> io::Result<()> {
        Ok(())
    }

    pub fn stop() {}

    pub fn start(exe: &Path) -> io::Result<()> {
        veldra_core::process::command(exe)
            .arg("run")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .map(|_| ())
    }
}

/// Registers the service at startup and starts it right away. The tray
/// icon is a plus: its failure does not make the registration fail.
pub fn install(exe: &Path) -> io::Result<()> {
    imp::install(exe)?;
    let _ = tray::install(exe);
    Ok(())
}

pub fn uninstall() -> io::Result<()> {
    let _ = tray::remove();
    imp::uninstall()
}

pub fn disable() -> io::Result<()> {
    let _ = tray::remove();
    imp::disable()
}

/// Before the service stops: the supervisor must not restart it.
pub fn stop() {
    imp::stop()
}

/// Starts the service now, without touching the automatic startup.
pub fn start(exe: &Path) -> io::Result<()> {
    imp::start(exe)
}
