//! Launching external programs without a console window.
//!
//! On Windows, a "console" program (veldrad, ffprobe, reg, powershell...)
//! launched from the Veldra window or from the service, which have no
//! console, opens its own black window for the duration of its run. Launched
//! every minute, it makes windows flash on the screen.
//!
//! All code therefore goes through [`command`] instead of `Command::new`: a
//! test (tests/sans_console.rs) rejects any `Command::new` elsewhere.

use std::ffi::OsStr;
use std::process::Command;

/// Windows `CREATE_NO_WINDOW` flag: no console for the process.
pub const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// `Command::new(program)`, without a console window on Windows. No effect
/// on other systems and on graphical programs. For tokio:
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
    fn launches_a_program() {
        let out = if cfg!(windows) {
            super::command("cmd").args(["/C", "echo ok"]).output()
        } else {
            super::command("sh").args(["-c", "echo ok"]).output()
        }
        .expect("program launched");
        assert!(out.status.success());
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "ok");
    }
}
