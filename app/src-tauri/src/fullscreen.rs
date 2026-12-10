//! Settings > Display, "True full screen".
//!
//! Option on: the window is in full screen (system taskbar
//! hidden) at opening and as soon as the option is ticked; the Maximize
//! button puts it back there after an exit by Esc or F11. Option off: the
//! window returns maximized normally, taskbar visible.
//!
//! Each window state change triggers a burst of resizes:
//! for `SETTLE_MS` after an intended change, they are
//! ignored, otherwise the window would go back to full screen on its own.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{Emitter, Manager};
use veldra_core::settings::Settings;

static ON: AtomicBool = AtomicBool::new(false);
/// Last intended state change (ms).
static CHANGED_AT: AtomicU64 = AtomicU64::new(0);
const SETTLE_MS: u64 = 1200;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn settling() -> bool {
    now_ms().saturating_sub(CHANGED_AT.load(Ordering::SeqCst)) < SETTLE_MS
}

/// Puts the window in full screen or in normal maximized window.
fn apply(window: &tauri::WebviewWindow, fullscreen: bool) {
    CHANGED_AT.store(now_ms(), Ordering::SeqCst);
    if fullscreen {
        // Go through a non-maximized window: some window managers
        // (GNOME, KDE) otherwise keep the taskbar.
        let _ = window.unmaximize();
        let _ = window.set_fullscreen(true);
    } else {
        let _ = window.set_fullscreen(false);
        let _ = window.maximize();
    }
    let _ = window.emit("plein-ecran", fullscreen);
}

/// Re-reading of the window state, option on: some
/// managers (Cinnamon on X11) maximize without sending a
/// usable resize.
const WATCH_EVERY: Duration = Duration::from_millis(700);

/// At startup: option on, the window opens in full screen.
pub fn init(app: &tauri::AppHandle) {
    let on = Settings::load().display.true_fullscreen;
    ON.store(on, Ordering::SeqCst);
    let watched = app.clone();
    let _ = std::thread::Builder::new()
        .name("plein-ecran".into())
        .spawn(move || loop {
            std::thread::sleep(WATCH_EVERY);
            if !ON.load(Ordering::SeqCst) || settling() {
                continue;
            }
            let Some(w) = watched.get_webview_window("main") else {
                continue;
            };
            if w.is_maximized().unwrap_or(false) && !w.is_fullscreen().unwrap_or(false) {
                apply(&w, true);
            }
        });
    if on {
        if let Some(window) = app.get_webview_window("main") {
            // After the window is shown, otherwise the manager ignores it.
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(400));
                apply(&window, true);
            });
        }
    }
}

/// Check after a resize already scheduled.
static PENDING: AtomicBool = AtomicBool::new(false);
/// The window manager announces the new size before the
/// "maximized" state: we re-read the state a bit later.
const CHECK_AFTER_MS: u64 = 300;

/// Maximize button with the option on: full screen.
pub fn on_resized(window: &tauri::Window) {
    if !ON.load(Ordering::SeqCst) || window.label() != "main" || settling() {
        return;
    }
    if PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(w) = window.app_handle().get_webview_window("main") else {
        PENDING.store(false, Ordering::SeqCst);
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(CHECK_AFTER_MS));
        PENDING.store(false, Ordering::SeqCst);
        if !ON.load(Ordering::SeqCst) || settling() {
            return;
        }
        let maximized = w.is_maximized().unwrap_or(false);
        let fullscreen = w.is_fullscreen().unwrap_or(false);
        if maximized && !fullscreen {
            apply(&w, true);
        }
    });
}

/// The option has just changed: the window follows right away.
#[tauri::command]
pub fn fullscreen_mode(window: tauri::WebviewWindow, on: bool) {
    let was = ON.swap(on, Ordering::SeqCst);
    let fullscreen = window.is_fullscreen().unwrap_or(false);
    if on && !fullscreen {
        apply(&window, true);
    } else if !on && (was || fullscreen) {
        apply(&window, false);
    }
}

/// The page sees its window maximized (screen size minus the
/// taskbar): with the option on, full screen. Independent of the state
/// reported by the window manager, unreliable on Cinnamon.
#[tauri::command]
pub fn fullscreen_enter(window: tauri::WebviewWindow) {
    if ON.load(Ordering::SeqCst) && !settling() {
        apply(&window, true);
    }
}

/// Esc or F11: exit from full screen, normal window (not maximized).
#[tauri::command]
pub fn fullscreen_leave(window: tauri::WebviewWindow) {
    if window.is_fullscreen().unwrap_or(false) {
        CHANGED_AT.store(now_ms(), Ordering::SeqCst);
        let _ = window.set_fullscreen(false);
        let _ = window.unmaximize();
        let _ = window.emit("plein-ecran", false);
    }
}
