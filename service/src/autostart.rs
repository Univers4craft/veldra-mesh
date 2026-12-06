//! Démarrage automatique du service, sans droits administrateur.
//!
//! - Linux : service systemd de l'utilisateur, relancé s'il s'arrête, et
//!   démarré avec le PC grâce au « lingering » (sinon à l'ouverture de session).
//!   Sans systemd : fichier de démarrage automatique du bureau (XDG).
//! - Windows : entrée « Run » du registre de l'utilisateur, lancée à chaque
//!   ouverture de session ; le client relance le service s'il ne répond plus.
//! - macOS : agent launchd de l'utilisateur (~/Library/LaunchAgents), lancé à
//!   l'ouverture de session et relancé s'il s'arrête.
//!
//! L'icône de la barre (`veldra --barre`) est inscrite et retirée avec lui.

use std::io;
use std::path::Path;

mod barre;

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
        fs::create_dir_all(path.parent().expect("chemin avec parent"))?;
        fs::write(&path, unit)?;
        systemctl(&["daemon-reload"])?;
        systemctl(&["enable", "--now", UNIT])?;
        systemctl(&["restart", UNIT])?;
        // Démarrage avec le PC, avant toute ouverture de session. Refusé sur
        // certains systèmes : le service démarrera alors à la connexion.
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

    /// Repli sans systemd : lancement à l'ouverture de session par le bureau.
    fn install_desktop(exe: &Path) -> io::Result<()> {
        let entry = format!(
            "[Desktop Entry]\nType=Application\nName=Veldra (service)\nExec=\"{}\" run\nNoDisplay=true\nX-GNOME-Autostart-enabled=true\n",
            exe.display()
        );
        let path = desktop_path()?;
        fs::create_dir_all(path.parent().expect("chemin avec parent"))?;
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

    /// Retire le démarrage automatique sans arrêter le service en cours.
    pub fn disable() -> io::Result<()> {
        let _ = systemctl(&["disable", UNIT]);
        let desktop = desktop_path()?;
        if desktop.exists() {
            fs::remove_file(desktop)?;
        }
        Ok(())
    }

    /// Démarre le service. Inscrit dans systemd, c'est systemd qui le lance :
    /// une instance lancée à côté prendrait ses ports, et le service de
    /// systemd échouerait en boucle (« Address already in use »).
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

    /// Le service suivi par systemd y est arrêté, sinon systemd le relance.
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

    /// ~/Library/LaunchAgents/<étiquette>.plist
    pub(super) fn agent_path(label: &str) -> io::Result<PathBuf> {
        let home =
            dirs::home_dir().ok_or_else(|| io::Error::other("dossier personnel introuvable"))?;
        Ok(home
            .join("Library/LaunchAgents")
            .join(format!("{label}.plist")))
    }

    /// Domaine launchd de la session de l'utilisateur (« gui/501 »).
    pub(super) fn domain() -> String {
        // SAFETY : getuid ne peut pas échouer.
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

    /// Texte XML échappé pour un plist.
    pub(super) fn xml(text: &str) -> String {
        text.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    }

    /// Une application ouverte sans avoir été glissée dans Applications
    /// tourne depuis une copie temporaire (« App Translocation ») qui
    /// disparaît au redémarrage : on n'y inscrit rien.
    pub(super) fn translocated(exe: &Path) -> bool {
        exe.to_string_lossy().contains("/AppTranslocation/")
    }

    pub(super) fn plist(label: &str, exe: &Path, arg: &str, keep_alive: bool) -> String {
        let keep = if keep_alive {
            // Pas de ProcessType « Background » : macOS bride alors le
            // processeur et le disque, trop pour un moteur torrent.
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

    /// Recharge l'agent : launchd ne relit pas un plist déjà chargé.
    /// `bootout` rend la main avant que l'ancien agent soit parti : le
    /// `bootstrap` qui suit est réessayé quelques secondes.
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
        fs::create_dir_all(path.parent().expect("chemin avec parent"))?;
        fs::write(&path, plist(LABEL, exe, "run", true))?;
        // launchd lance le service tout de suite (RunAtLoad).
        load(LABEL, &path)
    }

    /// Retire le démarrage automatique sans arrêter le service en cours :
    /// le plist disparaît, l'agent déjà chargé continue jusqu'à la
    /// fermeture de session.
    pub fn disable() -> io::Result<()> {
        let path = agent_path(LABEL)?;
        if path.exists() {
            fs::remove_file(path)?;
        }
        Ok(())
    }

    /// Démarre le service. Inscrit dans launchd, c'est launchd qui le lance :
    /// une instance lancée à côté prendrait ses ports.
    pub fn start(exe: &Path) -> io::Result<()> {
        if let Ok(path) = agent_path(LABEL) {
            if path.exists() {
                let target = format!("{}/{LABEL}", domain());
                // Agent arrêté par `stop` (bootout) : on le recharge.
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

    /// L'agent suivi par launchd est déchargé, sinon launchd le relance.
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
        fn plist_echappe_le_chemin() {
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

/// Inscrit le service au démarrage et le lance tout de suite. L'icône de la
/// barre est un plus : son échec ne fait pas échouer l'inscription.
pub fn install(exe: &Path) -> io::Result<()> {
    imp::install(exe)?;
    let _ = barre::install(exe);
    Ok(())
}

pub fn uninstall() -> io::Result<()> {
    let _ = barre::remove();
    imp::uninstall()
}

pub fn disable() -> io::Result<()> {
    let _ = barre::remove();
    imp::disable()
}

/// Avant l'arrêt du service : le superviseur ne doit pas le relancer.
pub fn stop() {
    imp::stop()
}

/// Lance le service maintenant, sans toucher au démarrage automatique.
pub fn start(exe: &Path) -> io::Result<()> {
    imp::start(exe)
}
