//! System notifications when the window is closed.
//!
//! The tray icon re-reads on each pass the Home notifications
//! (`/v1/notifications`). If a new one arrives while the
//! window is closed, it is also shown as a system notification: the
//! Windows bubble (toast), or the desktop notification on Linux (D-Bus,
//! GNOME, KDE, Cinnamon...). A click on it opens Veldra Mesh on what it
//! is about (`veldra --notif <link>`).
//!
//! Nothing is shown when the window is open (it already has its bell),
//! nor when "System notifications" is unticked in Settings ›
//! Display. The last notification seen is kept on disk: a
//! notification is never shown twice, even after a restart.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use veldra_core::interface::InterfacePrefs;
use veldra_core::local_api;
use veldra_core::paths;
use veldra_core::settings::Settings;

/// Argument that opens the window on a notification.
pub const ARG: &str = "--notif";
/// Beyond that, a single notification summarizes the others.
const MAX_SHOWN: usize = 3;

#[derive(Deserialize)]
struct Reply {
    #[serde(default)]
    items: Vec<Notice>,
}

#[derive(Deserialize, Clone)]
pub struct Notice {
    pub id: u64,
    pub at: u64,
    pub kind: String,
    #[serde(default)]
    pub vars: BTreeMap<String, String>,
    #[serde(default)]
    pub link: Option<String>,
    #[serde(default)]
    pub read: bool,
}

impl Notice {
    /// Numbers restart from 1 when the list is emptied: the date therefore
    /// comes before the number.
    fn key(&self) -> (u64, u64) {
        (self.at, self.id)
    }
}

/// Last notification already seen (shown, or seen in the window).
#[derive(Default, Serialize, Deserialize, PartialEq)]
struct Seen {
    at: u64,
    id: u64,
}

fn seen_file() -> PathBuf {
    paths::data_dir().join("notifications-systeme.json")
}

pub struct Watch {
    seen: Option<(u64, u64)>,
    texts: Option<(String, HashMap<String, String>)>,
}

impl Watch {
    pub fn new() -> Self {
        let seen = std::fs::read(seen_file())
            .ok()
            .and_then(|raw| serde_json::from_slice::<Seen>(&raw).ok())
            .map(|s| (s.at, s.id));
        Self { seen, texts: None }
    }

    /// One pass: re-reads the notifications and shows the new ones.
    pub fn tick(&mut self, app: &AppHandle) {
        let Some(items) = fetch() else { return };
        let fresh = pick_new(&items, self.seen);
        let newest = items.iter().map(Notice::key).max();
        let first_run = self.seen.is_none();
        if let Some(newest) = newest {
            if self.seen.is_none_or(|seen| newest > seen) {
                self.seen = Some(newest);
                let (at, id) = newest;
                if let Ok(json) = serde_json::to_vec(&Seen { at, id }) {
                    let _ = veldra_core::fsutil::write_private(&seen_file(), &json);
                }
            }
        } else if first_run {
            // Empty list: everything that arrives next is new.
            self.seen = Some((0, 0));
        }
        // First launch: old notifications are not shown.
        if first_run || fresh.is_empty() || crate::instance::window_open() {
            return;
        }
        if !Settings::load().system_notifications {
            return;
        }
        let texts = self.texts(app);
        if fresh.len() > MAX_SHOWN {
            let body = summary(&texts.0, fresh.len());
            show(&body, None);
            return;
        }
        // Oldest first: the most recent stays on top.
        for notice in fresh.iter().rev() {
            show(&text(&texts.1, notice), notice.link.clone());
        }
    }

    /// `notif.<kind>` texts of the interface language (re-read if it changes).
    fn texts(&mut self, app: &AppHandle) -> &(String, HashMap<String, String>) {
        let lang = InterfacePrefs::load(&paths::interface_file())
            .chat_room()
            .unwrap_or_else(|| "fr".into());
        if self.texts.as_ref().is_none_or(|(l, _)| *l != lang) {
            let table = load_texts(app, &lang);
            self.texts = Some((lang, table));
        }
        self.texts.as_ref().expect("texts loaded just above")
    }
}

fn fetch() -> Option<Vec<Notice>> {
    let raw = local_api::request("GET", "/v1/notifications", None).ok()?;
    serde_json::from_slice::<Reply>(&raw).ok().map(|r| r.items)
}

/// Unread notifications more recent than `seen`, most recent first
/// (the service order).
fn pick_new(items: &[Notice], seen: Option<(u64, u64)>) -> Vec<Notice> {
    let Some(seen) = seen else {
        return Vec::new();
    };
    items
        .iter()
        .filter(|n| !n.read && n.key() > seen)
        .cloned()
        .collect()
}

// --- Texts -----------------------------------------------------------------

/// Interface language files, in reading order: later ones
/// replace earlier ones (a missing key stays in English, as in
/// the interface).
fn locale_files(lang: &str) -> Vec<String> {
    match lang {
        "fr" => vec!["fr-home.js".into()],
        "es" | "de" | "it" | "pt" => vec!["en-home.js".into(), format!("{lang}.js")],
        _ => vec!["en-home.js".into()],
    }
}

fn load_texts(app: &AppHandle, lang: &str) -> HashMap<String, String> {
    let mut table = HashMap::new();
    for file in locale_files(lang) {
        if let Some(asset) = app.asset_resolver().get(format!("js/locales/{file}")) {
            table.extend(parse_locale(&String::from_utf8_lossy(&asset.bytes)));
        }
    }
    table
}

/// Reads the lines `'notif.<kind>': "text",` of a language file.
fn parse_locale(source: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for line in source.lines() {
        let line = line.trim_start();
        let Some(rest) = line.strip_prefix("'notif.") else {
            continue;
        };
        let Some((key, rest)) = rest.split_once('\'') else {
            continue;
        };
        let Some(rest) = rest.trim_start().strip_prefix(':') else {
            continue;
        };
        if let Some(value) = js_string(rest.trim_start()) {
            out.insert(key.to_owned(), value);
        }
    }
    out
}

/// JavaScript string between ' or " at the start of `s`.
fn js_string(s: &str) -> Option<String> {
    let mut chars = s.chars();
    let quote = chars.next().filter(|c| *c == '\'' || *c == '"')?;
    let mut out = String::new();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                other => out.push(other),
            },
            c if c == quote => return Some(out),
            c => out.push(c),
        }
    }
    None
}

/// Text of a notification, like `noticeText` of the interface.
fn text(table: &HashMap<String, String>, notice: &Notice) -> String {
    match table.get(&notice.kind) {
        Some(template) => fill(template, &notice.vars),
        None => notice
            .vars
            .get("text")
            .or_else(|| notice.vars.get("name"))
            .cloned()
            .unwrap_or_else(|| notice.kind.clone()),
    }
}

/// Replaces `{nom}` with the value `nom` (left as is if absent).
fn fill(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('}') {
            Some(end) if vars.contains_key(&after[..end]) => {
                out.push_str(&vars[&after[..end]]);
                rest = &after[end + 1..];
            }
            _ => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn summary(lang: &str, n: usize) -> String {
    match lang {
        "fr" => format!("Vous avez {n} nouvelles notifications"),
        "es" => format!("Tienes {n} notificaciones nuevas"),
        "de" => format!("Sie haben {n} neue Benachrichtigungen"),
        "it" => format!("Hai {n} nuove notifiche"),
        "pt" => format!("Você tem {n} novas notificações"),
        _ => format!("You have {n} new notifications"),
    }
}

// --- Display by the system ---------------------------------------------------

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const TITLE: &str = "Veldra Mesh";

/// Opens the window on `link` (on notifications without a link).
#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn open(link: Option<&str>) {
    if crate::instance::focus_window() {
        return;
    }
    if let Some(exe) = crate::update_prompt::installed_app() {
        crate::tray::spawn(exe, &[ARG, link.unwrap_or("")]);
    }
}

#[cfg(target_os = "linux")]
fn show(body: &str, link: Option<String>) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Threads waiting for a click: beyond that, the notification goes without.
    const MAX_WAITING: usize = 8;
    static WAITING: AtomicUsize = AtomicUsize::new(0);

    let mut notification = notify_rust::Notification::new();
    notification
        .appname(TITLE)
        .summary(TITLE)
        .body(&escape_markup(body))
        .icon("veldra-mesh");
    let wait = WAITING.load(Ordering::Relaxed) < MAX_WAITING;
    if wait {
        notification.action("default", TITLE);
    }
    match notification.show() {
        Ok(handle) if wait => {
            WAITING.fetch_add(1, Ordering::Relaxed);
            std::thread::spawn(move || {
                handle.wait_for_action(|action| {
                    if action == "default" {
                        open(link.as_deref());
                    }
                });
                WAITING.fetch_sub(1, Ordering::Relaxed);
            });
        }
        Ok(_) => {}
        Err(e) => crate::app_log::write(&format!("system notification failed: {e}")),
    }
}

/// Notification servers read a bit of markup in the text.
#[cfg(any(target_os = "linux", test))]
fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(windows)]
fn show(body: &str, link: Option<String>) {
    use tauri_winrt_notification::Toast;
    // Identifier set by the installer on the Start menu shortcut.
    // The portable version has no shortcut: Windows would refuse the
    // bubble, so it goes through PowerShell's.
    let app_id = if paths::is_portable() {
        Toast::POWERSHELL_APP_ID
    } else {
        "org.veldra.app"
    };
    let shown = Toast::new(app_id)
        .title(TITLE)
        .text1(body)
        .on_activated(move |_| {
            open(link.as_deref());
            Ok(())
        })
        .show();
    if let Err(e) = shown {
        crate::app_log::write(&format!("system notification failed: {e}"));
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_body: &str, _link: Option<String>) {}

// --- Window opened from a notification -----------------------------------

static OPENED_WITH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Window startup: keeps the link passed by `veldra --notif <link>`.
pub fn remember_launch() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(ARG) {
        let link = args.next().unwrap_or_default();
        *OPENED_WITH.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
    }
}

/// Link of the notification that opened the window, only once: `None`
/// without a notification, `""` for a notification without a link.
#[tauri::command]
pub fn notif_link_take() -> Option<String> {
    OPENED_WITH.lock().unwrap_or_else(|e| e.into_inner()).take()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(id: u64, at: u64, read: bool) -> Notice {
        Notice {
            id,
            at,
            kind: "fini".into(),
            vars: BTreeMap::new(),
            link: None,
            read,
        }
    }

    #[test]
    fn only_new_unread() {
        let items = vec![
            notice(3, 30, false),
            notice(2, 20, true),
            notice(1, 10, false),
        ];
        assert!(pick_new(&items, None).is_empty());
        let fresh = pick_new(&items, Some((10, 1)));
        assert_eq!(fresh.iter().map(|n| n.id).collect::<Vec<_>>(), vec![3]);
        // List emptied: numbers restart from 1, but the date is more recent.
        let after_clear = vec![notice(1, 50, false)];
        assert_eq!(pick_new(&after_clear, Some((30, 3))).len(), 1);
    }

    #[test]
    fn reads_language_files() {
        let src = r#"
export const frHome = {
    'notif.title': "Notifications",
    'notif.episode': "Nouvel épisode de {title} : {episode}",
    'notif.it': 'L\'épisode {x}',
    'other.key': "rien",
};"#;
        let t = parse_locale(src);
        assert_eq!(t["episode"], "Nouvel épisode de {title} : {episode}");
        assert_eq!(t["it"], "L'épisode {x}");
        assert!(!t.contains_key("other.key"));
    }

    #[test]
    fn real_files_have_the_texts() {
        let fr = parse_locale(include_str!("../../ui/js/locales/fr-home.js"));
        let es = parse_locale(include_str!("../../ui/js/locales/es.js"));
        assert!(fr["fini"].contains("{name}"));
        assert!(es["fini"].contains("{name}"));
    }

    #[test]
    fn filled_text() {
        let mut table = HashMap::new();
        table.insert(
            "episode".into(),
            "Nouvel épisode de {title} : {episode} {x}".into(),
        );
        let mut n = notice(1, 1, false);
        n.kind = "episode".into();
        n.vars.insert("title".into(), "Lupin".into());
        n.vars.insert("episode".into(), "S03E01".into());
        assert_eq!(text(&table, &n), "Nouvel épisode de Lupin : S03E01 {x}");
        n.kind = "inconnu".into();
        n.vars.insert("name".into(), "Film".into());
        assert_eq!(text(&table, &n), "Film");
        assert_eq!(escape_markup("a<b>&c"), "a&lt;b&gt;&amp;c");
    }
}
