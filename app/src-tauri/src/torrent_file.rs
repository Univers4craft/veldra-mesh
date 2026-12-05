//! « Générer un .torrent » depuis une fiche : le service fabrique le
//! fichier (voir `service/src/torrent/export.rs`), on l'enregistre ici où
//! l'utilisateur le choisit.

use base64::Engine as _;
use serde_json::{json, Value};
use tauri_plugin_dialog::DialogExt;

use crate::commands::{blocking, CommandResult};
use crate::proxy::service;

/// À rappeler tant que la réponse est `{"state":"recherche"}`. Quand le
/// fichier est prêt, ouvre « Enregistrer sous » : `{"state":"enregistre",
/// "path":…}` ou `{"state":"annule"}`. Les erreurs du service
/// (`{"state":"erreur","code":…}`) passent telles quelles.
#[tauri::command]
pub async fn torrent_file(app: tauri::AppHandle, magnet: String) -> CommandResult<Value> {
    let reply = service(
        "POST",
        "/v1/torrents/fichier".into(),
        Some(json!({ "magnet": magnet })),
    )
    .await?;
    if reply["state"] != "pret" {
        return Ok(reply);
    }
    let name = reply["name"].as_str().unwrap_or("veldra").to_owned();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(reply["torrent"].as_str().unwrap_or_default())
        .map_err(|_| "Réponse inattendue du service.".to_owned())?;
    blocking(move || {
        let Some(target) = app
            .dialog()
            .file()
            .set_file_name(format!("{}.torrent", safe_name(&name)))
            .add_filter("Torrent", &["torrent"])
            .blocking_save_file()
            .and_then(|p| p.into_path().ok())
        else {
            return Ok(json!({ "state": "annule" }));
        };
        let target = if target.extension().is_some_and(|e| e == "torrent") {
            target
        } else {
            let mut t = target.into_os_string();
            t.push(".torrent");
            t.into()
        };
        std::fs::write(&target, &bytes)
            .map_err(|e| format!("Impossible d'écrire le fichier : {e}"))?;
        Ok(json!({ "state": "enregistre", "path": target.to_string_lossy() }))
    })
    .await
}

/// Nom de fichier sûr sous Windows comme sous Linux.
fn safe_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    let short: String = cleaned.chars().take(150).collect();
    if short.is_empty() {
        "veldra".into()
    } else {
        short
    }
}

#[cfg(test)]
mod tests {
    use super::safe_name;

    #[test]
    fn nom_de_fichier_sur() {
        assert_eq!(safe_name("Film: Le/Retour?"), "Film_ Le_Retour_");
        assert_eq!(safe_name(" .. "), "veldra");
    }
}
