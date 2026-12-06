//! Fenêtre de bande-annonce, ouverte dans un processus à part.
//!
//! WebKitGTK peut planter en lisant YouTube (vu sous Linux : erreur de
//! segmentation dans le processus de l'interface). Dans un processus à
//! part, seul ce lecteur se ferme : Veldra Mesh reste ouvert, et la
//! bande-annonce part alors dans le navigateur du système.

use std::process::Child;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::commands::CommandResult;
use crate::system::{is_youtube, open_youtube};

/// Argument qui lance Veldra Mesh en simple lecteur de bande-annonce.
const ARG: &str = "--bande-annonce";

/// Un plantage plus tard que ce délai suit une lecture déjà commencée :
/// pas de nouvelle ouverture dans le navigateur.
const CRASH_WINDOW: Duration = Duration::from_secs(120);

static PLAYER: Mutex<Option<Child>> = Mutex::new(None);

/// Adresse à lire si l'application a été lancée en lecteur.
pub fn requested() -> Option<String> {
    let mut args = std::env::args().skip(1);
    (args.next()? == ARG)
        .then(|| args.next())
        .flatten()
        .filter(|url| is_watch(url))
}

fn is_watch(url: &str) -> bool {
    url.starts_with("https://www.youtube.com/watch?v=") && is_youtube(url)
}

/// Ouvre le lecteur (en remplaçant le précédent). Une simple recherche
/// YouTube, ou un lecteur impossible à lancer, part dans le navigateur.
pub fn open(url: &str) -> CommandResult<()> {
    if !is_watch(url) {
        return open_youtube(url);
    }
    let Ok(exe) = std::env::current_exe() else {
        return open_youtube(url);
    };
    let mut player = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut old) = player.take() {
        let _ = old.kill();
        let _ = old.wait();
    }
    let Ok(child) = veldra_core::process::command(exe).arg(ARG).arg(url).spawn() else {
        return open_youtube(url);
    };
    *player = Some(child);
    drop(player);
    let url = url.to_owned();
    std::thread::spawn(move || watch(url));
    Ok(())
}

/// Attend la fin du lecteur ; s'il a planté peu après son ouverture, la
/// bande-annonce s'ouvre dans le navigateur.
fn watch(url: String) {
    let started = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(500));
        let mut player = PLAYER.lock().unwrap_or_else(|e| e.into_inner());
        let Some(child) = player.as_mut() else {
            return; // remplacé par un autre lecteur
        };
        match child.try_wait() {
            Ok(None) => continue,
            Ok(Some(status)) => {
                *player = None;
                if !status.success() && started.elapsed() < CRASH_WINDOW {
                    let _ = open_youtube(&url);
                }
                return;
            }
            Err(_) => {
                *player = None;
                return;
            }
        }
    }
}

/// Lance le lecteur seul : une fenêtre YouTube, sans fenêtre principale ni
/// commandes de l'application.
pub fn run(url: String) {
    let mut context = crate::context();
    context.config_mut().app.windows.clear();
    tauri::Builder::default()
        .setup(move |app| {
            let parsed: tauri::Url = url.parse()?;
            tauri::WebviewWindowBuilder::new(
                app,
                "bande-annonce",
                tauri::WebviewUrl::External(parsed),
            )
            .title("Bande-annonce")
            .inner_size(1100.0, 680.0)
            .min_inner_size(480.0, 300.0)
            .center()
            .on_navigation(|url| {
                if host_allowed(url) {
                    return true;
                }
                let _ = open_in_browser(url.as_str());
                false
            })
            .build()?;
            Ok(())
        })
        .run(context)
        .expect("impossible d'ouvrir la bande-annonce");
}

fn host_allowed(url: &tauri::Url) -> bool {
    url.scheme() == "https"
        && url.host_str().is_some_and(|h| {
            ["youtube.com", "google.com", "google.fr"]
                .iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
        })
}

/// Lien sorti du lecteur : ouvert dans le navigateur, seulement en https.
fn open_in_browser(url: &str) -> CommandResult<()> {
    if !url.starts_with("https://") || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(String::new());
    }
    let mut command = if cfg!(windows) {
        let mut c = veldra_core::process::command("rundll32");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        veldra_core::process::command("xdg-open")
    };
    command
        .arg(url)
        .spawn()
        .map(|_| ())
        .map_err(|_| String::new())
}
