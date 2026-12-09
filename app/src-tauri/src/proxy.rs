//! Relais vers l'API locale du service : catalogue, téléchargements et
//! réglages. Le service refait toutes les validations ; ici on vérifie
//! seulement la forme des identifiants avant de les mettre dans une URL.

use serde_json::{json, Value};
use veldra_core::local_api;

use crate::commands::{blocking, CommandResult};

/// Message reconnu par l'interface, qui réessaie seule quelques secondes après.
pub(crate) const SERVICE_DOWN: &str = "Le service Veldra redémarre…";
/// Import ou suppression d'un tunnel WireGuard : sous Windows, le temps
/// d'accepter la demande d'autorisation administrateur.
const WIREGUARD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5 * 60);

pub(crate) async fn service(
    method: &'static str,
    path: String,
    body: Option<Value>,
) -> CommandResult<Value> {
    service_timeout(method, path, body, local_api::DEFAULT_TIMEOUT).await
}

/// Comme `service`, pour une demande qui peut être longue (publication).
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
            // Service arrêté : relancé tout de suite, l'interface réessaie.
            Err(local_api::ClientError::Unreachable) => {
                crate::service::ensure_running();
                return Err(SERVICE_DOWN.to_owned());
            }
            // Service en train de démarrer : l'interface patiente, sans le relancer.
            Err(local_api::ClientError::Refused(m)) if m == local_api::STARTING => {
                return Err(SERVICE_DOWN.to_owned());
            }
            // Service débordé (gros import) : l'interface réessaie, sans relance.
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

/// Recherche trop longue : réponse « occupé », l'interface réessaie.
pub(crate) const SERVICE_BUSY: &str = "Le catalogue est très occupé…";
/// Une recherche du catalogue peut prendre ce temps (compteurs à refaire
/// pendant un ménage) : au-delà, « occupé ».
const SEARCH_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// Service arrêté : le catalogue est lu directement sur le disque.
///
/// Avec `attendre` (grille du catalogue), rien ne bascule tout seul : le
/// service arrêté ou débordé renvoie `SERVICE_DOWN` ou `SERVICE_BUSY`, et
/// l'interface patiente en disant pourquoi ; elle ne demande la lecture du
/// disque (`secours`) que si le service ne revient pas.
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
            // Délai dépassé, ou lecture coupée par le service (503).
            Err(local_api::ClientError::Busy) => Err(SERVICE_BUSY.to_owned()),
            Err(local_api::ClientError::Refused(m)) if m.contains("très occupé") => {
                Err(SERVICE_BUSY.to_owned())
            }
            Err(e) => Err(e.to_string()),
        }
    })
    .await
}

/// Avancement de la recherche en cours (voir `etapes` côté service) :
/// lu pendant « Charger plus » pour dire l'étape en cours.
#[tauri::command]
pub async fn catalogue_step(id: String) -> CommandResult<Value> {
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
        return Err("Numéro de suivi invalide.".into());
    }
    service("GET", format!("/v1/catalogue/etape/{id}"), None).await
}

/// Pose la recherche aux autres Veldra connectés (voir `recherche` côté
/// service) : jusqu'à 20 pairs, quelques secondes chacun.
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

/// Fiche du catalogue d'un téléchargement (d'après l'empreinte du torrent).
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

/// « Vérifier » sur une fiche : relevé DHT immédiat de son torrent (quelques
/// secondes à une demi-minute).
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

/// Ouvre la bande-annonce d'une fiche dans le lecteur de Veldra Mesh. Seules les pages
/// de YouTube sont ouvertes, quelle que soit la réponse du service.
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
    // TMDB peut prendre jusqu'à 8 s, plus la lecture de la fiche.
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

/// État des sources : nombre de fiches par origine et dernier import.
#[tauri::command]
pub async fn catalogue_sources() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/sources".into(), None).await
}

/// Relit maintenant toutes les sources actives, ou seulement `source`.
#[tauri::command]
pub async fn catalogue_import(source: Option<String>) -> CommandResult<Value> {
    let body = source.map(|id| serde_json::json!({ "source": id }));
    service("POST", "/v1/catalogue/import".into(), body).await
}

/// Partageurs masqués (Réglages › Catalogue).
#[tauri::command]
pub async fn catalogue_masked() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/masques".into(), None).await
}

/// Masque tout ce qui vient d'un partageur (sa clé de publication).
#[tauri::command]
pub async fn catalogue_mask(publisher: String, name: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let body = json!({ "publisher": publisher.to_ascii_lowercase(), "name": name });
    service("POST", "/v1/catalogue/masques".into(), Some(body)).await
}

/// Ne masque plus un partageur.
#[tauri::command]
pub async fn catalogue_unmask(publisher: String) -> CommandResult<Value> {
    if !is_hex(&publisher, 64) {
        return Err("Partageur inconnu.".into());
    }
    let key = publisher.to_ascii_lowercase();
    service("DELETE", format!("/v1/catalogue/masques/{key}"), None).await
}

/// Chaînes suivies : partageurs suivis par leur clé.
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

/// Chaînes vues : plus de nouveautés à compter (une seule, ou toutes).
#[tauri::command]
pub async fn channels_seen(publisher: Option<String>) -> CommandResult<Value> {
    if publisher.as_deref().is_some_and(|p| !is_hex(p, 64)) {
        return Err("Partageur inconnu.".into());
    }
    let body = json!({ "publisher": publisher.map(|p| p.to_ascii_lowercase()) });
    service("POST", "/v1/chaines/vues".into(), Some(body)).await
}

/// Même fichier publié plusieurs fois : les copies d'une fiche.
#[tauri::command]
pub async fn catalogue_copies(id: String) -> CommandResult<Value> {
    if !is_hex(&id, 32) {
        return Err("Fiche introuvable.".into());
    }
    service("GET", format!("/v1/catalogue/fiche/{id}/copies"), None).await
}

/// Rangement façon Plex / Jellyfin (Réglages › Téléchargements).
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

/// Statistiques personnelles sur `days` jours (0 : tout).
#[tauri::command]
pub async fn stats(days: u32) -> CommandResult<Value> {
    service(
        "GET",
        format!("/v1/statistiques?jours={}", days.min(400)),
        None,
    )
    .await
}

/// Alertes par mot-clé (onglet « Alertes » de Demandes).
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

/// Sources proposées par les autres utilisateurs.
#[tauri::command]
pub async fn catalogue_proposals() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/proposals".into(), None).await
}

/// Relance une source d'infos (`tmdb`, `igdb`…), ou toutes sans `source`.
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

/// Les .torrent existants qui correspondent à un dossier.
#[tauri::command]
pub async fn shares_torrents(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/torrents".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// Vrai si ce .torrent est marqué privé (refusé pour un partage).
#[tauri::command]
pub async fn shares_torrent_private(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/torrent-prive".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// Nombre de sous-dossiers d'un dossier (proposition « bibliothèque »).
#[tauri::command]
pub async fn shares_folders(path: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/sous-dossiers".into(),
        Some(json!({ "path": path })),
    )
    .await
}

/// Éléments d'un dossier, leur type et ses .torrent (« choisir les éléments ») :
/// où en est l'analyse, l'interface redemande tant qu'elle n'est pas finie.
#[tauri::command]
pub async fn shares_analyse(path: String, fresh: bool) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/shares/analyse".into(),
        Some(json!({ "path": path, "fresh": fresh })),
    )
    .await
}

/// L'élément de chaque .torrent, retrouvé ou choisi à la main.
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

/// Port, place disque et file d'attente du moteur torrent.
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

/// Fichiers du torrent d'une fiche et exécutables repérés, sans rien
/// télécharger : à rappeler tant que la réponse est `{"state":"recherche"}`.
#[tauri::command]
pub async fn torrent_contents(magnet: String) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/torrents/contenu".into(),
        Some(json!({ "magnet": magnet })),
    )
    .await
}

/// Durée de partage d'un téléchargement : `days` jours après la fin, ou
/// jusqu'à `until` (secondes Unix). Ni l'un ni l'autre : sans fin.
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

/// VPN : carte choisie, état (aucun, actif, coupé) et cartes de ce PC.
#[tauri::command]
pub async fn vpn_status() -> CommandResult<Value> {
    service("GET", "/v1/vpn".into(), None).await
}

/// Importe le fichier WireGuard (.conf) d'un fournisseur de VPN.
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

/// Supprime un tunnel importé (nom « vwg-… » seulement).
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

/// Redémarre le service (nouveaux ports) : il est relancé par le démarrage
/// automatique, ou par le client s'il ne répond plus.
#[tauri::command]
pub async fn service_restart() -> CommandResult<Value> {
    let reply = service("POST", "/v1/restart".into(), None).await?;
    blocking(|| {
        // systemd relance le service après 5 s ; sinon (Windows), on le relance.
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

/// État des mises à jour, avec le numéro de version de cette fenêtre.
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

/// Réglages › Mises à jour : « github », « pair » ou « aucune ».
#[tauri::command]
pub async fn update_set_source(source: String) -> CommandResult<Value> {
    service(
        "PUT",
        "/v1/maj/source".into(),
        Some(json!({ "source": source })),
    )
    .await
}

/// Installer les mises à jour sans demander (faux par défaut).
#[tauri::command]
pub async fn update_set_auto(auto: bool) -> CommandResult<Value> {
    service(
        "PUT",
        "/v1/maj/source".into(),
        Some(json!({ "auto": auto })),
    )
    .await
}

/// « Installer » : la version téléchargée et vérifiée remplace l'actuelle.
#[tauri::command]
pub async fn update_install() -> CommandResult<Value> {
    service("POST", "/v1/maj/installer".into(), None).await
}

/// Clé du créateur (lettres « Un mot au créateur »).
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

/// Transition : contre-signe la dernière version validée sur GitHub avec
/// l'ancienne clé, pour les versions d'avant.
#[tauri::command]
pub async fn update_countersign() -> CommandResult<Value> {
    service("POST", "/v1/maj/contresigner".into(), None).await
}

/// Relance la fenêtre sur ses fichiers mis à jour.
#[tauri::command]
pub fn app_restart(app: tauri::AppHandle) {
    // La nouvelle fenêtre hérite de la variable : elle ne prend pas
    // l'ancienne, encore ouverte un instant, pour une seconde fenêtre.
    std::env::set_var(crate::instance::RESTARTING, "1");
    app.restart();
}

/// Onglet Scan : sources d'infos en direct et chiffres du catalogue.
#[tauri::command]
pub async fn scan_status() -> CommandResult<Value> {
    service("GET", "/v1/scan".into(), None).await
}

/// Rescan complet de la base : avancement.
#[tauri::command]
pub async fn rescan_status() -> CommandResult<Value> {
    service("GET", "/v1/catalogue/rescan".into(), None).await
}

/// Lance le rescan complet (sans effet s'il tourne déjà).
#[tauri::command]
pub async fn rescan_start() -> CommandResult<Value> {
    service("POST", "/v1/catalogue/rescan".into(), Some(json!({}))).await
}

/// Annule le rescan complet.
#[tauri::command]
pub async fn rescan_cancel() -> CommandResult<Value> {
    service(
        "POST",
        "/v1/catalogue/rescan/annuler".into(),
        Some(json!({})),
    )
    .await
}

/// Calendrier : événements et sorties d'un mois.
#[tauri::command]
pub async fn calendar_month(
    month: String,
    sources: String,
    country: String,
    language: String,
) -> CommandResult<Value> {
    // Seuls lettres, chiffres, tirets et virgules passent dans l'adresse.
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

/// Outil « Créer un torrent » : état de la création en cours.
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

/// Sous-titres OpenSubtitles : recherche par titre et langue.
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

/// Sous-titres OpenSubtitles : texte du fichier choisi.
#[tauri::command]
pub async fn subtitles_download(file_id: u64) -> CommandResult<Value> {
    service(
        "POST",
        "/v1/sous-titres/telecharger".into(),
        Some(json!({ "file_id": file_id })),
    )
    .await
}
