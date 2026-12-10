//! Relay to the local API of the service: catalogue, downloads and
//! settings. The service redoes all validations; here we only check
//! the form of identifiers before putting them in a URL.

use serde_json::{json, Value};
use veldra_core::local_api;

use crate::commands::{blocking, CommandResult};

/// Message recognized by the interface, which retries by itself a few seconds later.
pub(crate) const SERVICE_DOWN: &str = "Le service Veldra redémarre…";
/// Import or deletion of a WireGuard tunnel: on Windows, the time
/// to accept the administrator authorization prompt.
const WIREGUARD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub(crate) async fn service(
    method: &'static str,
    path: String,
    body: Option<Value>,
) -> CommandResult<Value> {
    service_timeout(method, path, body, local_api::DEFAULT_TIMEOUT).await
}

/// Like `service`, for a request that can be long (publishing).
pub(crate) async fn service_timeout(
    method: &'static str,
    path: String,
    body: Option<Value>,
    timeout: std::time::Duration,
) -> CommandResult<Value> {
    blocking(move || {
        let bytes = body.map(|b| b.to_string().into_bytes());
        let raw = match local_api::request_with_timeout(method, &path, bytes.as_deref(), timeout) {
            Ok((_, raw)) => raw,
            // Service stopped: restarted right away, the interface retries.
            Err(local_api::ClientError::Unreachable) => {
                crate::service::ensure_running();
                return Err(SERVICE_DOWN.to_owned());
            }
            // Service starting up: the interface waits, without restarting it.
            Err(local_api::ClientError::Refused(m)) if m == local_api::STARTING => {
                return Err(SERVICE_DOWN.to_owned());
            }
            // Service overloaded (big import): the interface retries, without restart.
            Err(local_api::ClientError::Busy) => return Err(SERVICE_DOWN.to_owned()),
            Err(e) => return Err(e.to_string()),
        };
        serde_json::from_slice(&raw).map_err(|_| "Réponse inattendue du service.".to_owned())
    })
    .await
}

fn is_hex(value: &str, len: usize) -> bool {
    value.len() == len && value.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Search too long: "busy" answer, the interface retries.
pub(crate) const SERVICE_BUSY: &str = "Le catalogue est très occupé…";
/// A catalogue search can take this long (counters to redo
/// during housekeeping): beyond that, "busy".
const SEARCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Service stopped: the catalogue is read directly from disk.
///
/// With `attendre` (catalogue grid), nothing switches by itself: the
/// stopped or overloaded service returns `SERVICE_DOWN` or `SERVICE_BUSY`, and
/// the interface waits while saying why; it only asks for the disk
/// read (`secours`) if the service does not come back.
#[tauri::command]
pub async fn catalogue_search(query: Value) -> CommandResult<Value> {
    let mut query = query;
    let flag = |q: &mut Value, key: &str| {
        q.as_object_mut()
            .and_then(|o| o.remove(key))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    let wait = flag(&mut query, "attendre");
    if flag(&mut query, "secours") {
        return blocking(move || crate::offline_catalogue::search(&query)).await;
    }
    let path = "/v1/catalogue/search".to_owned();
    if !wait {
        return match service("POST", path, Some(query.clone())).await {
            Err(e) if e == SERVICE_DOWN => {
                blocking(move || crate::offline_catalogue::search(&query)).await
            }
            other => other,
        };
    }
    blocking(move || {
        let bytes = query.to_string().into_bytes();
        match local_api::request_with_timeout("POST", &path, Some(&bytes), SEARCH_TIMEOUT) {
            Ok((_, raw)) => serde_json::from_slice(&raw)
                .map_err(|_| "Réponse inattendue du service.".to_owned()),
            Err(local_api::ClientError::Unreachable) => {
                crate::service::ensure_running();
                Err(SERVICE_DOWN.to_owned())
            }
            Err(local_api::ClientError::Refused(m)) if m == local_api::STARTING => {
                Err(SERVICE_DOWN.to_owned())
            }
            // Timeout exceeded, or read cut off by the service (503).
            Err(local_api::ClientError::Busy) => Err(SERVICE_BUSY.to_owned()),
            Err(local_api::ClientError::Refused(m)) if m.contains("très occupé") => {
                Err(SERVICE_BUSY.to_owned())
            }
            Err(e) => Err(e.to_string()),
        }
    })
    .await
}

/// Progress of the search in progress (see `etapes` on the service side):
/// read during "Load more" to tell the current step.
#[tauri::command]
pub async fn catalogue_step(id: String) -> CommandResult<Value> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Numéro de suivi invalide.".into());
    }
    service("GET", format!("/v1/catalogue/etape/{id}"), None).await
}

/// Sends the search to the other connected Veldra instances (see `recherche` on the
/// service side): up to 20 peers, a few seconds each.
#[tauri::command]
pub async fn catalogue_remote_search(query: Value) -> CommandResult<Value> {
    service_timeout(
        "POST",
        "/v1/catalogue/recherche-distante".into(),
        Some(query),
        std::time::Duration::from_secs(30),
    )
    .await
}

/// Catalogue listing of a download (from the torrent fingerprint).
#[tauri::command]
pub async fn catalogue_torrent(hash: String) -> CommandResult<Value> {
    if !is_hex(&hash, 40) {
        return Err("Aucune fiche pour ce téléchargement.".into());
    }
    service("GET", format!("/v1/catalogue/torrent/{hash}"), None).await
}

#[tauri::command]
pub async fn catalogue_listing(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Err("Fiche introuvable.".into());
    }
    service("GET", format!("/v1/catalogue/fiche/{id}"), None).await
}

/// "Verify" on a listing: immediate DHT lookup of its torrent (a few
/// seconds to half a minute).
#[tauri::command]
pub async fn catalogue_listing_recheck(id: String, auto: Option<bool>) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Err("Fiche introuvable.".into());
    }
    service_timeout(
        "POST",
        format!("/v1/catalogue/fiche/{id}/sante"),
        Some(json!({ "auto": auto.unwrap_or(false) })),
        std::time::Duration::from_secs(90),
    )
    .await
}

/// Opens the trailer of a listing in the Veldra Mesh player. Only YouTube
/// pages are opened, whatever the service answers.
#[tauri::command]
pub async fn trailer_open(id: String, lang: String) -> CommandResult<()> {
    if !is_hex(&id, 32) {
        return Err("Fiche introuvable.".into());
    }
    let lang = if lang.len() == 2 && lang.bytes().all(|b| b.is_ascii_lowercase()) {
        lang
    } else {
        "fr".into()
    };
    // TMDB can take up to 8 s, plus the reading of the listing.
    let reply = service_timeout(
        "GET",
        format!("/v1/catalogue/bande-annonce/{id}?langue={lang}"),
        None,
        std::time::Duration::from_secs(25),
    )
    .await?;
    let url = reply["url"].as_str().unwrap_or_default().to_owned();
    crate::trailer::open(&url)
}

#[tauri::command]
pub async fn catalogue_image(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Ok(json!({ "image_hex": null }));
    }
    match service("GET", format!("/v1/catalogue/image/{id}"), None).await {
        Err(e) if e == SERVICE_DOWN => blocking(move || crate::offline_catalogue::image(&id)).await,
        other => other,
    }
}

/// Sources state: number of listings per origin and last import.
#[tauri::command]
pub async fn catalogue_sources() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/sources".into(), None).await
}

/// Re-reads all active sources now, or only `source`.
#[tauri::command]
pub async fn catalogue_import(source: Option<String>) -> CommandResult<Value> {
    let body = source.map(|id| serde_json::json!({ "source": id }));
    service("POST", "/v1/catalogue/import".into(), body).await
}

/// Hidden sharers (Settings › Catalogue).
#[tauri::command]
pub async fn catalogue_masked() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/masques".into(), None).await
}

/// Hides everything that comes from a sharer (their publishing key).
#[tauri::command]
pub async fn catalogue_mask(publisher: String, name: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let body = json!({ "publisher": publisher.to_ascii_lowercase(), "name": name });
    service("POST", "/v1/catalogue/masques".into(), Some(body)).await
}

/// Stops hiding a sharer.
#[tauri::command]
pub async fn catalogue_unmask(publisher: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let key = publisher.to_ascii_lowercase();
    service("DELETE", format!("/v1/catalogue/masques/{key}"), None).await
}

/// Followed channels: sharers followed by their key.
#[tauri::command]
pub async fn channels_list() -> CommandResult<Value> {
    service("GET", "/v1/chaines".into(), None).await
}

#[tauri::command]
pub async fn channel_follow(publisher: String, name: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let body = json!({ "publisher": publisher.to_ascii_lowercase(), "name": name });
    service("POST", "/v1/chaines".into(), Some(body)).await
}

#[tauri::command]
pub async fn channel_unfollow(publisher: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let key = publisher.to_ascii_lowercase();
    service("DELETE", format!("/v1/chaines/{key}"), None).await
}

#[tauri::command]
pub async fn channel_notify(publisher: String, on: bool) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let key = publisher.to_ascii_lowercase();
    service(
        "POST",
        format!("/v1/chaines/{key}/prevenir"),
        Some(json!({ "on": on })),
    )
    .await
}

/// Channels seen: no more news to count (a single one, or all).
#[tauri::command]
pub async fn channels_seen(publisher: Option<String>) -> CommandResult<Value> {
    if publisher.as_deref().is_some_and(|p| !is_hex(p, 64)) {
        return Err("Partageur inconnu.".into());
    }
    let body = json!({ "publisher": publisher.map(|p| p.to_ascii_lowercase()) });
    service("POST", "/v1/chaines/vues".into(), Some(body)).await
}

/// Same file published several times: the copies of a listing.
#[tauri::command]
pub async fn catalogue_copies(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Err("Fiche introuvable.".into());
    }
    service("GET", format!("/v1/catalogue/fiche/{id}/copies"), None).await
}

/// Plex / Jellyfin-style organization (Settings › Downloads).
#[tauri::command]
pub async fn library_get() -> CommandResult<Value> {
    service("GET", "/v1/rangement".into(), None).await
}

#[tauri::command]
pub async fn library_set(config: Value) -> CommandResult<Value> {
    service("PUT", "/v1/rangement".into(), Some(config)).await
}

#[tauri::command]
pub async fn library_preview(config: Value) -> CommandResult<Value> {
    service("POST", "/v1/rangement/apercu".into(), Some(config)).await
}

#[tauri::command]
pub async fn library_organize_all() -> CommandResult<Value> {
    service_timeout(
        "POST",
        "/v1/rangement/ranger-tout".into(),
        None,
        std::time::Duration::from_secs(120),
    )
    .await
}

#[tauri::command]
pub async fn library_test_server() -> CommandResult<Value> {
    service("POST", "/v1/rangement/serveur".into(), None).await
}

/// Personal statistics over `days` days (0: all).
#[tauri::command]
pub async fn stats(days: u32) -> CommandResult<Value> {
    service(
        "GET",
        format!("/v1/statistiques?jours={}", days.min(400)),
        None,
    )
    .await
}

/// Keyword alerts ("Alerts" tab of Requests).
#[tauri::command]
pub async fn alerts_list() -> CommandResult<Value> {
    service("GET", "/v1/alertes".into(), None).await
}

fn alert_body(
    words: String,
    category: Option<String>,
    quality: Option<String>,
    publishers: String,
) -> Value {
    json!({ "words": words, "category": category, "quality": quality, "publishers": publishers })
}

#[tauri::command]
pub async fn alert_add(
    words: String,
    category: Option<String>,
    quality: Option<String>,
    publishers: String,
) -> CommandResult<Value> {
    let body = alert_body(words, category, quality, publishers);
    service("POST", "/v1/alertes".into(), Some(body)).await
}

#[tauri::command]
pub async fn alert_update(
    id: u32,
    words: String,
    category: Option<String>,
    quality: Option<String>,
    publishers: String,
) -> CommandResult<Value> {
    let body = alert_body(words, category, quality, publishers);
    service("PUT", format!("/v1/alertes/{id}"), Some(body)).await
}

#[tauri::command]
pub async fn alert_remove(id: u32) -> CommandResult<Value> {
    service("DELETE", format!("/v1/alertes/{id}"), None).await
}

#[tauri::command]
pub async fn alerts_seen(id: Option<u32>) -> CommandResult<Value> {
    service("POST", "/v1/alertes/vues".into(), Some(json!({ "id": id }))).await
}

/// Sources proposed by other users.
#[tauri::command]
pub async fn catalogue_proposals() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/proposals".into(), None).await
}

/// Restarts an info source (`tmdb`, `igdb`...), or all without `source`.
#[tauri::command]
pub async fn catalogue_enrich(source: Option<String>) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/catalogue/enrich".into(),
        Some(json!({ "source": source })),
    )
    .await
}

#[tauri::command]
pub async fn shares_list() -> CommandResult<Value> {
    service("GET", "/v1/shares".into(), None).await
}

/// Existing .torrent files that match a folder.
#[tauri::command]
pub async fn shares_torrents(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/torrents".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// True if this .torrent is marked private (refused for a share).
#[tauri::command]
pub async fn shares_torrent_private(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/torrent-prive".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// Number of subfolders of a folder ("library" proposal).
#[tauri::command]
pub async fn shares_folders(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/sous-dossiers".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// Elements of a folder, their type and its .torrent files ("choose the elements"):
/// how the analysis is going, the interface asks again until it is finished.
#[tauri::command]
pub async fn shares_analyse(path: String, fresh: bool) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/analyse".into(),
        Some(json!({ "path": path, "fresh": fresh })),
    )
    .await
}

/// The element of each .torrent, found or chosen by hand.
#[tauri::command]
pub async fn shares_associate(path: String, torrents: Value) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/associer".into(),
        Some(json!({ "path": path, "torrents": torrents })),
    )
    .await
}

#[tauri::command]
pub async fn torrents_list() -> CommandResult<Value> {
    service("GET", "/v1/torrents".into(), None).await
}

/// Port, disk space and queue of the torrent engine.
#[tauri::command]
pub async fn torrents_health() -> CommandResult<Value> {
    service("GET", "/v1/torrents/etat".into(), None).await
}

#[tauri::command]
pub async fn torrent_add(magnet: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/torrents".into(),
        Some(json!({ "magnet": magnet })),
    )
    .await
}

/// Files of the torrent of a listing and executables spotted, without
/// downloading anything: to call again as long as the answer is `{"state":"recherche"}`.
#[tauri::command]
pub async fn torrent_contents(magnet: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/torrents/contenu".into(),
        Some(json!({ "magnet": magnet })),
    )
    .await
}

/// Share duration of a download: `days` days after the end, or
/// until `until` (Unix seconds). Neither: no end.
#[tauri::command]
pub async fn torrent_seed_time(
    id: String,
    days: Option<u32>,
    until: Option<i64>,
) -> CommandResult<Value> {
    if !is_hex(&id, 40) {
        return Err("Action impossible.".into());
    }
    service(
        "POST",
        format!("/v1/torrents/{id}/duree"),
        Some(json!({ "days": days, "until": until })),
    )
    .await
}

#[tauri::command]
pub async fn torrent_action(id: String, action: String) -> CommandResult<Value> {
    const ACTIONS: [&str; 4] = ["pause", "reprendre", "supprimer", "supprimer-fichiers"];
    if !is_hex(&id, 40) || !ACTIONS.contains(&action.as_str()) {
        return Err("Action impossible.".into());
    }
    service("POST", format!("/v1/torrents/{id}/{action}"), None).await
}

#[tauri::command]
pub async fn settings_get() -> CommandResult<Value> {
    service("GET", "/v1/settings".into(), None).await
}

/// VPN: chosen card, state (none, active, cut) and cards of this PC.
#[tauri::command]
pub async fn vpn_status() -> CommandResult<Value> {
    service("GET", "/v1/vpn".into(), None).await
}

/// Imports the WireGuard (.conf) file of a VPN provider.
#[tauri::command]
pub async fn vpn_wireguard_import(path: String) -> CommandResult<Value> {
    service_timeout(
        "POST",
        "/v1/vpn/wireguard".into(),
        Some(serde_json::json!({ "path": path })),
        WIREGUARD_TIMEOUT,
    )
    .await
}

/// Deletes an imported tunnel (name "vwg-…" only).
#[tauri::command]
pub async fn vpn_wireguard_remove(name: String) -> CommandResult<Value> {
    let valid = name.starts_with("vwg-")
        && name.len() <= 15
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !valid {
        return Err("Tunnel introuvable.".into());
    }
    service_timeout(
        "DELETE",
        format!("/v1/vpn/wireguard/{name}"),
        None,
        WIREGUARD_TIMEOUT,
    )
    .await
}

#[tauri::command]
pub async fn settings_put(settings: Value) -> CommandResult<Value> {
    service("PUT", "/v1/settings".into(), Some(settings)).await
}

/// Restarts the service (new ports): it is restarted by the automatic
/// startup, or by the client if it no longer answers.
#[tauri::command]
pub async fn service_restart() -> CommandResult<Value> {
    let reply = service("POST", "/v1/restart".into(), None).await?;
    blocking(|| {
        // systemd restarts the service after 5 s; otherwise (Windows), we restart it.
        std::thread::sleep(std::time::Duration::from_secs(7));
        if veldra_core::local_api::fetch_status().is_err() {
            if let Ok(mut child) = crate::service::spawn("start") {
                std::thread::spawn(move || child.wait());
            }
        }
        Ok(())
    })
    .await?;
    Ok(reply)
}

/// Update state, with the version number of this window.
#[tauri::command]
pub async fn update_status() -> CommandResult<Value> {
    let mut status = service("GET", "/v1/maj".into(), None).await?;
    status["app_build"] = json!(veldra_core::release::current_build());
    Ok(status)
}

#[tauri::command]
pub async fn update_check() -> CommandResult<Value> {
    service("POST", "/v1/maj/verifier".into(), None).await
}

/// Settings › Updates: "github", "pair" or "aucune".
#[tauri::command]
pub async fn update_set_source(source: String) -> CommandResult<Value> {
    service(
        "PUT",
        "/v1/maj/source".into(),
        Some(json!({ "source": source })),
    )
    .await
}

/// Install updates without asking (false by default).
#[tauri::command]
pub async fn update_set_auto(auto: bool) -> CommandResult<Value> {
    service(
        "PUT",
        "/v1/maj/source".into(),
        Some(json!({ "auto": auto })),
    )
    .await
}

/// "Install": the downloaded and verified version replaces the current one.
#[tauri::command]
pub async fn update_install() -> CommandResult<Value> {
    service("POST", "/v1/maj/installer".into(), None).await
}

/// Creator key ("A note to the creator" letters).
#[tauri::command]
pub async fn update_set_creator(key: String) -> CommandResult<Value> {
    service(
        "PUT",
        "/v1/maj/createur".into(),
        Some(json!({ "cle": key })),
    )
    .await
}

#[tauri::command]
pub async fn update_forget_creator() -> CommandResult<Value> {
    service("DELETE", "/v1/maj/createur".into(), None).await
}

/// Transition: counter-signs the latest version validated on GitHub with
/// the old key, for earlier versions.
#[tauri::command]
pub async fn update_countersign() -> CommandResult<Value> {
    service("POST", "/v1/maj/contresigner".into(), None).await
}

/// Restarts the window on its updated files.
#[tauri::command]
pub fn app_restart(app: tauri::AppHandle) {
    // The new window inherits the variable: it does not take
    // the old one, still open for a moment, for a second window.
    std::env::set_var(crate::instance::RESTARTING, "1");
    app.restart();
}

/// Scan tab: live info sources and catalogue figures.
#[tauri::command]
pub async fn scan_status() -> CommandResult<Value> {
    service("GET", "/v1/scan".into(), None).await
}

/// Full rescan of the database: progress.
#[tauri::command]
pub async fn rescan_status() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/rescan".into(), None).await
}

/// Starts the full rescan (no effect if it is already running).
#[tauri::command]
pub async fn rescan_start() -> CommandResult<Value> {
    service("POST", "/v1/catalogue/rescan".into(), Some(json!({}))).await
}

/// Cancels the full rescan.
#[tauri::command]
pub async fn rescan_cancel() -> CommandResult<Value> {
    service(
        "POST",
        "/v1/catalogue/rescan/annuler".into(),
        Some(json!({})),
    )
    .await
}

/// Calendar: events and releases of a month.
#[tauri::command]
pub async fn calendar_month(
    month: String,
    sources: String,
    country: String,
    language: String,
) -> CommandResult<Value> {
    // Only letters, digits, hyphens and commas go in the address.
    let safe = |v: &str| -> String {
        v.chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == ',')
            .take(64)
            .collect()
    };
    let path = format!(
        "/v1/calendrier?mois={}&sources={}&pays={}&langue={}",
        safe(&month),
        safe(&sources),
        safe(&country),
        safe(&language)
    );
    service("GET", path, None).await
}

#[tauri::command]
pub async fn calendar_save(event: Value) -> CommandResult<Value> {
    service("POST", "/v1/calendrier/evenements".into(), Some(event)).await
}

#[tauri::command]
pub async fn calendar_delete(id: String) -> CommandResult<Value> {
    if !id.chars().all(|c| c.is_ascii_hexdigit()) || id.is_empty() || id.len() > 40 {
        return Err("Événement inconnu.".into());
    }
    service("DELETE", format!("/v1/calendrier/evenements/{id}"), None).await
}

/// "Create a torrent" tool: state of the creation in progress.
#[tauri::command]
pub async fn maker_status() -> CommandResult<Value> {
    service("GET", "/v1/outils/torrent".into(), None).await
}

#[tauri::command]
pub async fn maker_start(path: String, trackers: Vec<String>) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/outils/torrent".into(),
        Some(json!({ "path": path, "trackers": trackers })),
    )
    .await
}

/// OpenSubtitles subtitles: search by title and language.
#[tauri::command]
pub async fn subtitles_search(query: String, lang: String) -> CommandResult<Value> {
    if query.len() > 400 || lang.len() > 8 {
        return Err("Recherche trop longue.".into());
    }
    service(
        "POST",
        "/v1/sous-titres/recherche".into(),
        Some(json!({ "query": query, "lang": lang })),
    )
    .await
}

/// OpenSubtitles subtitles: text of the chosen file.
#[tauri::command]
pub async fn subtitles_download(file_id: u64) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/sous-titres/telecharger".into(),
        Some(json!({ "file_id": file_id })),
    )
    .await
}
