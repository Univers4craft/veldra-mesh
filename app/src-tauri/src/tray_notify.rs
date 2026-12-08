//! Notifications du système quand la fenêtre est fermée.
//!
//! L'icône de la barre relit à chaque passage les notifications de
//! l'Accueil (`/v1/notifications`). Si une nouvelle arrive pendant que la
//! fenêtre est fermée, elle s'affiche aussi en notification du système : la
//! bulle de Windows (toast), ou la notification du bureau sous Linux (D-Bus,
//! GNOME, KDE, Cinnamon…). Un clic dessus ouvre Veldra Mesh sur ce dont elle
//! parle (`veldra --notif <lien>`).
//!
//! Rien ne s'affiche quand la fenêtre est ouverte (elle a déjà sa cloche),
//! ni quand « Notifications du système » est décoché dans Réglages ›
//! Affichage. La dernière notification vue est gardée sur le disque : une
//! notification ne s'affiche jamais deux fois, même après un redémarrage.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use veldra_core::interface::InterfacePrefs;
use veldra_core::local_api;
use veldra_core::paths;
use veldra_core::settings::Settings;

/// Argument qui ouvre la fenêtre sur une notification.
pub const ARG: &str = "--notif";
/// Au-delà, une seule notification résume les autres.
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
    /// Les numéros repartent de 1 quand la liste est vidée : la date passe
    /// donc avant le numéro.
    fn key(&self) -> (u64, u64) {
        (self.at, self.id)
    }
}

/// Dernière notification déjà vue (affichée, ou vue dans la fenêtre).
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

    /// Un passage : relit les notifications et affiche les nouvelles.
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
            // Liste vide : tout ce qui arrive ensuite est nouveau.
            self.seen = Some((0, 0));
        }
        // Premier lancement : les anciennes notifications ne s'affichent pas.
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
        // Les plus anciennes d'abord : la plus récente reste au-dessus.
        for notice in fresh.iter().rev() {
            show(&text(&texts.1, notice), notice.link.clone());
        }
    }

    /// Textes `notif.<kind>` de la langue de l'interface (relus si elle change).
    fn texts(&mut self, app: &AppHandle) -> &(String, HashMap<String, String>) {
        let lang = InterfacePrefs::load(&paths::interface_file())
            .chat_room()
            .unwrap_or_else(|| "fr".into());
        if self.texts.as_ref().is_none_or(|(l, _)| *l != lang) {
            let table = load_texts(app, &lang);
            self.texts = Some((lang, table));
        }
        self.texts.as_ref().expect("textes chargés juste au-dessus")
    }
}

fn fetch() -> Option<Vec<Notice>> {
    let raw = local_api::request("GET", "/v1/notifications", None).ok()?;
    serde_json::from_slice::<Reply>(&raw).ok().map(|r| r.items)
}

/// Notifications non lues plus récentes que `seen`, les plus récentes d'abord
/// (l'ordre du service).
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

// --- Textes ----------------------------------------------------------------

/// Fichiers de langue de l'interface, dans l'ordre de lecture : les suivants
/// remplacent les précédents (une clé absente reste en anglais, comme dans
/// l'interface).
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

/// Lit les lignes `'notif.<kind>': "texte",` d'un fichier de langue.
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

/// Chaîne JavaScript entre ' ou " au début de `s`.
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

/// Texte d'une notification, comme `noticeText` de l'interface.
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

/// Remplace `{nom}` par la valeur `nom` (laissé tel quel si absente).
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

// --- Affichage par le système ------------------------------------------------

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
const TITLE: &str = "Veldra Mesh";

/// Ouvre la fenêtre sur `link` (sur les notifications sans lien).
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
    /// Fils qui attendent un clic : au-delà, la notification part sans.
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
        Err(e) => crate::journal::write(&format!("notification du système impossible : {e}")),
    }
}

/// Les serveurs de notifications lisent un peu de balisage dans le texte.
#[cfg(any(target_os = "linux", test))]
fn escape_markup(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(windows)]
fn show(body: &str, link: Option<String>) {
    use tauri_winrt_notification::Toast;
    // Identifiant posé par l'installateur sur le raccourci du menu Démarrer.
    // La version portable n'a pas de raccourci : Windows refuserait la
    // bulle, elle passe donc par celui de PowerShell.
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
        crate::journal::write(&format!("notification du système impossible : {e}"));
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
fn show(_body: &str, _link: Option<String>) {}

// --- Fenêtre ouverte depuis une notification -----------------------------------

static OPENED_WITH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

/// Démarrage de la fenêtre : garde le lien passé par `veldra --notif <lien>`.
pub fn remember_launch() {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() == Some(ARG) {
        let link = args.next().unwrap_or_default();
        *OPENED_WITH.lock().unwrap_or_else(|e| e.into_inner()) = Some(link);
    }
}

/// Lien de la notification qui a ouvert la fenêtre, une seule fois : `None`
/// sans notification, `""` pour une notification sans lien.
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
    fn seules_les_nouvelles_non_lues() {
        let items = vec![
            notice(3, 30, false),
            notice(2, 20, true),
            notice(1, 10, false),
        ];
        assert!(pick_new(&items, None).is_empty());
        let fresh = pick_new(&items, Some((10, 1)));
        assert_eq!(fresh.iter().map(|n| n.id).collect::<Vec<_>>(), vec![3]);
        // Liste vidée : les numéros repartent de 1, mais la date est plus récente.
        let after_clear = vec![notice(1, 50, false)];
        assert_eq!(pick_new(&after_clear, Some((30, 3))).len(), 1);
    }

    #[test]
    fn lit_les_fichiers_de_langue() {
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
    fn les_vrais_fichiers_ont_les_textes() {
        let fr = parse_locale(include_str!("../../ui/js/locales/fr-home.js"));
        let es = parse_locale(include_str!("../../ui/js/locales/es.js"));
        assert!(fr["fini"].contains("{name}"));
        assert!(es["fini"].contains("{name}"));
    }

    #[test]
    fn texte_rempli() {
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
