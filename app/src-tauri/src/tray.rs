//! Notification area icon (`veldra --barre`).
//!
//! A lightweight separate process, with no window or web page: it shows what
//! the service is doing when the window is closed. It only reads the local
//! API, every 10 s at most; it never restarts the service on its own.
//! It also shows new notifications as system
//! notifications (see `tray_notify`).
//! A single icon at a time (see `instance`). Without a usable
//! notification area, it stops without saying anything.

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

/// Argument that launches Veldra Mesh as a plain tray icon.
const ARG: &str = "--barre";
/// Never more often: each pass queries the service.
const EVERY: Duration = Duration::from_secs(10);
/// The catalogue is re-read one pass out of three.
const CATALOGUE_EVERY: u32 = 3;

type Lines = [MenuItem<Wry>; 4];

pub fn requested() -> bool {
    std::env::args().nth(1).as_deref() == Some(ARG)
}

/// Launches the icon separately. If it already runs, the new process
/// stops right away.
pub fn launch() {
    match installed_app() {
        Some(exe) => spawn(exe, &[ARG]),
        None => crate::app_log::write("tray icon: veldra not found next to the program"),
    }
}

/// Main window closed: launches the tray icon, then exits as soon as
/// it holds its port. If it does not come up, the process stays there,
/// window hidden, so that a new launch brings it back.
pub fn hand_over(app: AppHandle) {
    std::thread::spawn(move || {
        launch();
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(250));
            if instance::claim(instance::TRAY_PORT).is_none() {
                crate::app_log::write("window closed, tray icon launched");
                app.exit(0);
                return;
            }
        }
        crate::app_log::write("tray icon absent after 10 s: window kept hidden");
    });
}

/// Launches a process without a console, awaited in a separate thread (no zombie).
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
        Err(e) => crate::app_log::write(&format!("lancement impossible : {e}")),
    }
}

pub fn run() {
    let Some(lock) = instance::claim(instance::TRAY_PORT) else {
        crate::app_log::write("tray icon already launched");
        return;
    };
    crate::app_log::write("tray icon: starting");
    let lang = Lang::detect();
    let mut context = crate::context();
    context.config_mut().app.windows.clear();
    let built = tauri::Builder::default()
        .setup(move |app| {
            // macOS: the icon lives in the menu bar, with no Dock icon.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);
            let handle = app.handle().clone();
            // AppIndicator absent (Linux): the library panics at
            // load time. No icon possible, we stop quietly.
            match catch_unwind(AssertUnwindSafe(|| create(&handle, lang))) {
                Ok(Ok((tray, lines))) => {
                    crate::app_log::write("tray icon displayed");
                    poll(handle, tray, lines, lock, lang)
                }
                Ok(Err(e)) => {
                    crate::app_log::write(&format!("tray icon failed: {e}"));
                    std::process::exit(0)
                }
                Err(_) => {
                    crate::app_log::write(
                        "tray icon failed (no notification area)",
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
            crate::app_log::write(&format!("tray icon: start failed: {e}"));
            return;
        }
    };
    app.run(|_, event| {
        // Without a window, nothing must close the icon except the menu.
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

/// Re-reads the service state and updates the icon, every 10 s.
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
            // Window closed: new notifications go through the system.
            notices.tick(&app);
            // New version installed: the icon restarts on it.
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

/// Dates of the installed files: a change signals an update
/// (the two files are replaced one after the other).
fn installed_stamp() -> [Option<SystemTime>; 2] {
    let modified = |path: Option<PathBuf>| {
        path.and_then(|p| std::fs::metadata(p).ok())
            .and_then(|m| m.modified().ok())
    };
    [modified(installed_app()), modified(service_exe())]
}
