//! Lancement des programmes externes sans fenêtre de console.
//!
//! Sous Windows, un programme « console » (veldrad, ffprobe, reg, powershell…)
//! lancé depuis la fenêtre de Veldra ou depuis le service, qui n'ont pas de
//! console, ouvre sa propre fenêtre noire le temps de son exécution. Lancé
//! toutes les minutes, il fait clignoter des fenêtres sur l'écran.
//!
//! Tout le code passe donc par [`command`] au lieu de `Command::new` : un
//! test (tests/sans_console.rs) refuse tout `Command::new` ailleurs.

use std::ffi::OsStr;
use std::process::Command;

/// Drapeau Windows `CREATE_NO_WINDOW` : pas de console pour le processus.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new(program)`, sans fenêtre de console sous Windows. Sans effet
/// sur les autres systèmes et sur les programmes graphiques. Pour tokio :
/// `tokio::process::Command::from(command(…))`.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

#[cfg(test)]
mod tests {
    #[test]
    fn lance_un_programme() {
        let out = if cfg!(windows) {
            super::command("cmd").args(["/C", "echo ok"]).output()
        } else {
            super::command("sh").args(["-c", "echo ok"]).output()
        }
        .expect("programme lancé");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
    }
}
