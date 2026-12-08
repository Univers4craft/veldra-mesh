//! Icône de la zone de notification (`veldra --barre`).
//!
//! Un processus léger à part, sans fenêtre ni page web : il montre ce que
//! fait le service quand la fenêtre est fermée. Il ne fait que lire l'API
//! locale, toutes les 10 s au plus ; il ne relance jamais le service seul.
//! Il affiche aussi les nouvelles notifications en notifications du
//! système (voir `tray_notify`).
//! Une seule icône à la fois (voir `instance`). Sans zone de notification
//! utilisable, il s'arrête sans rien dire.

use std::net::TcpListener;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{TrayIcon, TrayIconBuilder};
use tauri::{AppHandle, RunEvent, Wry};

use crate::instance;
use crate::service::service_exe;
use crate::tray_status::{self as status, Lang};
use crate::update_prompt::installed_app;

/// Argument qui lance Veldra Mesh en simple icône de la barre.
const ARG: &str = "--barre";
/// Jamais plus souvent : chaque passage interroge le service.
const EVERY: Duration = Duration::from_secs(10);
/// Le catalogue est relu un passage sur trois.
const CATALOGUE_EVERY: u32 = 3;

type Lines = [MenuItem<Wry>; 4];

pub fn requested() -> bool {
    std::env::args().nth(1).as_deref() == Some(ARG)
}

/// Lance l'icône à part. Si elle tourne déjà, le nouveau processus
/// s'arrête aussitôt.
pub fn launch() {
    match installed_app() {
        Some(exe) => spawn(exe, &[ARG]),
        None => crate::journal::write("icône de la barre : veldra introuvable à côté du programme"),
    }
}

/// Fenêtre principale fermée : lance l'icône de la barre, puis quitte dès
/// qu'elle tient son port. Si elle ne vient pas, le processus reste là,
/// fenêtre cachée, pour qu'un nouveau lancement la ramène.
pub fn hand_over(app: AppHandle) {
    std::thread::spawn(move || {
        launch();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if instance::claim(instance::TRAY_PORT).is_none() {
                crate::journal::write("fenêtre fermée, icône de la barre lancée");
                app.exit(0);
                return;
            }
        }
        crate::journal::write("icône de la barre absente après 10 s : fenêtre gardée cachée");
    });
}

/// Lance un processus sans console, attendu dans un fil à part (pas de zombie).
pub(crate) fn spawn(exe: PathBuf, args: &[&str]) {
    let mut command = veldra_core::process::command(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => crate::journal::write(&format!("lancement impossible : {e}")),
    }
}

pub fn run() {
    let Some(lock) = instance::claim(instance::TRAY_PORT) else {
        crate::journal::write("icône de la barre déjà lancée");
        return;
    };
    crate::journal::write("icône de la barre : démarrage");
    let lang = Lang::detect();
    let mut context = crate::context();
    context.config_mut().app.windows.clear();
    let built = tauri::Builder::default()
        .setup(move |app| {
            // macOS : l'icône vit dans la barre des menus, sans icône dans le Dock.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            // AppIndicator absent (Linux) : la bibliothèque panique au
            // chargement. Pas d'icône possible, on s'arrête sans bruit.
            match catch_unwind(AssertUnwindSafe(|| create(&handle, lang))) {
                Ok(Ok((tray, lines))) => {
                    crate::journal::write("icône de la barre affichée");
                    poll(handle, tray, lines, lock, lang)
                }
                Ok(Err(e)) => {
                    crate::journal::write(&format!("icône de la barre impossible : {e}"));
                    std::process::exit(0)
                }
                Err(_) => {
                    crate::journal::write(
                        "icône de la barre impossible (pas de zone de notification)",
                    );
                    std::process::exit(0)
                }
            }
            Ok(())
        })
        .build(context);
    let app = match built {
        Ok(app) => app,
        Err(e) => {
            crate::journal::write(&format!("icône de la barre : démarrage impossible : {e}"));
            return;
        }
    };
    app.run(|_, event| {
        // Sans fenêtre, rien ne doit fermer l'icône à part le menu.
        if let RunEvent::ExitRequested {
            code: None, api, ..
        } = event
        {
            api.prevent_exit();
        }
    });
}

fn create(app: &AppHandle, lang: Lang) -> tauri::Result<(TrayIcon, Lines)> {
    let line = |text: &str| MenuItem::new(app, text, false, None::<&str>);
    let lines = [line("Veldra Mesh")?, line("…")?, line("…")?, line("…")?];
    let action =
        |id: &str, fr, en| MenuItem::with_id(app, id, lang.pick(fr, en), true, None::<&str>);
    let open = action("ouvrir", "Ouvrir Veldra Mesh", "Open Veldra Mesh")?;
    let quit = action("quitter", "Quitter la barre", "Close this icon")?;
    let stop = action(
        "arreter",
        "Arrêter le service et quitter",
        "Stop the service and quit",
    )?;
    let menu = Menu::with_items(
        app,
        &[
            &lines[0],
            &lines[1],
            &lines[2],
            &lines[3],
            &PredefinedMenuItem::separator(app)?,
            &open,
            &PredefinedMenuItem::separator(app)?,
            &quit,
            &stop,
        ],
    )?;
    let mut builder = TrayIconBuilder::with_id("barre")
        .tooltip("Veldra Mesh")
        .menu(&menu)
        .on_menu_event(on_menu);
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    Ok((builder.build(app)?, lines))
}

fn on_menu(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "ouvrir" => {
            if !instance::focus_window() {
                if let Some(exe) = installed_app() {
                    spawn(exe, &[]);
                }
            }
        }
        "quitter" => app.exit(0),
        "arreter" => {
            if let Some(exe) = service_exe() {
                spawn(exe, &["stop"]);
            }
            app.exit(0);
        }
        _ => {}
    }
}

/// Relit l'état du service et met l'icône à jour, toutes les 10 s.
fn poll(app: AppHandle, tray: TrayIcon, lines: Lines, lock: TcpListener, lang: Lang) {
    std::thread::spawn(move || {
        let mut shown: [String; 4] = Default::default();
        let mut catalogue = None;
        let mut installed = installed_stamp();
        let mut tick = 0u32;
        let mut notices = crate::tray_notify::Watch::new();
        loop {
            let texts = match status::fetch_live() {
                Some(live) => {
                    if catalogue.is_none() || tick % CATALOGUE_EVERY == 0 {
                        catalogue = status::fetch_catalogue().or(catalogue);
                    }
                    status::lines(&live, catalogue.as_ref(), lang)
                }
                None => {
                    catalogue = None;
                    let down = status::down_text(lang).to_owned();
                    [down, "—".into(), "—".into(), "—".into()]
                }
            };
            if texts != shown {
                for (item, text) in lines.iter().zip(&texts) {
                    let _ = item.set_text(text);
                }
                let _ = tray.set_tooltip(Some(status::tooltip(&texts)));
                shown = texts;
            }
            // Fenêtre fermée : les nouvelles notifications passent par le système.
            notices.tick(&app);
            // Nouvelle version installée : l'icône repart dessus.
            let stamp = installed_stamp();
            if stamp != installed {
                installed = stamp;
                if crate::update_prompt::pending() {
                    drop(lock);
                    launch();
                    app.exit(0);
                    return;
                }
            }
            tick = tick.wrapping_add(1);
            std::thread::sleep(EVERY);
        }
    });
}

/// Dates des fichiers installés : un changement signale une mise à jour
/// (les deux fichiers sont remplacés l'un après l'autre).
fn installed_stamp() -> [Option<SystemTime>; 2] {
    let modified = |path: Option<PathBuf>| {
        path.and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
    };
    [modified(installed_app()), modified(service_exe())]
}
