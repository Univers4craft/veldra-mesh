//! `/v1/serveur` routes of the local API (Settings › Server).
//!
//! - `GET /v1/serveur`: registered connections (without secrets), the one being
//!   driven (`active`) and the current task.
//! - `PUT /v1/serveur`: adds (without `id`) or edits a connection
//!   `{id?, name, type, host, port, username, auth, password?, key?, passphrase?, token?}`.
//!   `type` is `linux` (SSH), `docker` or `nas` (container: `token` instead of SSH).
//!   Establishes no connection.
//! - `DELETE /v1/serveur/connexions/{id}`: deletes the connection and its secrets (the relay stays).
//! - `POST /v1/serveur/connecter`: `{id}` drives it from now on, then tests the connection.
//! - `POST /v1/serveur/deconnecter`: no longer drives any connection.
//! - `POST /v1/serveur/tester`: tests the driven connection (system and fingerprint).
//! - `POST /v1/serveur/confiance`: accepts the server's new key.
//! - `POST /v1/serveur/installer`: installs or updates the relay (task).
//! - `POST /v1/serveur/desinstaller`: `{donnees}` (task).
//! - `GET /v1/serveur/tache`: task progress.
//! - `GET /v1/serveur/etat`: relay state.
//! - `PUT /v1/serveur/config`: relay settings, then restart.
//! - `GET /v1/serveur/journal`: end of the relay log.
//! - `POST /v1/serveur/action`: `{action}` demarrer, arreter, redemarrer,
//!   seance (disk sleep).
//! - `POST /v1/serveur/torznab`: `{action}` etat, cle, lan-oui, lan-non (relay Torznab).
//! - `GET /v1/serveur/cle`: fingerprint and date of the copy kept on this PC.
//! - `POST /v1/serveur/cle/lire`: server keys (in clear, so that
//!   the application encrypts them with the password in the file; updates
//!   this PC's copy).
//! - `PUT /v1/serveur/pageweb`: `{active, acces}` turns the server's web
//!   page on or off (public access, network or tunnel).
//! - `POST /v1/serveur/pageweb/ouvrir`: address to open (SSH tunnel opened
//!   if needed); `DELETE /v1/serveur/pageweb/tunnel` closes it.
//! - `PUT /v1/serveur/cle`: puts keys back on the server (`{"copie": true}`
//!   for this PC's copy), which restarts.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};

use super::{distant, Auth, Config, Kind, NewSecrets, Type};
use crate::api::{body, Reply};
use crate::peers::PeerList;
use crate::relay::RelayConfig;
use crate::update::Updater;

#[derive(Deserialize)]
struct Save {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "type")]
    kind_choice: Type,
    host: String,
    #[serde(default = "ssh_port")]
    port: u16,
    #[serde(default)]
    username: String,
    #[serde(default = "password_auth")]
    auth: Auth,
    #[serde(default)]
    token: Option<String>,
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    key: Option<String>,
    #[serde(default)]
    passphrase: Option<String>,
}

fn ssh_port() -> u16 {
    22
}

fn password_auth() -> Auth {
    Auth::Password
}

#[derive(Deserialize)]
struct Uninstall {
    #[serde(default)]
    #[serde(rename = "donnees")]
    data: bool,
}

#[derive(Deserialize)]
struct Choose {
    id: String,
}

#[derive(Deserialize)]
struct Action {
    action: String,
}

pub struct Context<'a> {
    pub rt: &'a tokio::runtime::Handle,
    pub updater: &'a Arc<Updater>,
    pub peers: &'a PeerList,
}

pub fn route(cx: &Context<'_>, request: &mut Request, path: &[&str]) -> Reply {
    let bad = |e: String| (400, e);
    let remote = |e: String| (502, e);
    match (request.method().clone(), path) {
        (Method::Get, [""]) => Ok(list_json()),
        (Method::Put, [""]) => {
            let save: Save = body(request)?;
            if save.port == 0 {
                return Err((400, "Port SSH invalide.".into()));
            }
            let too_long = [&save.password, &save.key, &save.passphrase, &save.token]
                .iter()
                .any(|s| s.as_ref().is_some_and(|s| s.len() > 16 * 1024));
            if too_long {
                return Err((400, "Secret trop long.".into()));
            }
            let kind = save.kind_choice.kind();
            let direct = kind == Kind::Direct;
            let host = super::clean_host(&save.host).map_err(bad)?;
            let config = Config {
                id: save.id.unwrap_or_default(),
                name: super::clean_name(&save.name, &host),
                kind_choice: save.kind_choice,
                kind,
                host,
                port: save.port,
                username: if direct {
                    String::new()
                } else {
                    super::clean_username(&save.username).map_err(bad)?
                },
                auth: save.auth,
                fingerprint: String::new(),
                installed: direct,
                last_ok: None,
            };
            let secrets = if direct {
                // No SSH secret for a container, only the token.
                NewSecrets {
                    token: save.token.map(|t| t.trim().to_owned()),
                    password: None,
                    key: None,
                    passphrase: None,
                }
            } else {
                NewSecrets {
                    token: None,
                    password: save.password,
                    key: save
                        .key
                        .map(|k| k.trim().to_owned() + "\n")
                        .filter(|k| k.len() > 1),
                    passphrase: save.passphrase,
                }
            };
            super::save(config, secrets).map_err(bad)?;
            Ok(list_json())
        }
        (Method::Delete, ["connexions", id]) => {
            super::delete(id).map_err(bad)?;
            Ok(list_json())
        }
        (Method::Post, ["connecter"]) => {
            let ask: Choose = body(request)?;
            super::set_active(Some(&ask.id)).map_err(bad)?;
            let test = distant::test().map_err(remote)?;
            super::mark_ok(&ask.id);
            Ok(test)
        }
        (Method::Post, ["deconnecter"]) => {
            super::set_active(None).map_err(bad)?;
            Ok(list_json())
        }
        (Method::Post, ["tester"]) => distant::test().map_err(remote),
        (Method::Post, ["confiance"]) => {
            let mut config = super::load().ok_or((404, "Aucun serveur.".to_owned()))?;
            config.fingerprint.clear();
            super::store(&config).map_err(bad)?;
            distant::test().map_err(remote)
        }
        (Method::Post, ["installer"]) => {
            distant::install(cx.rt.clone(), cx.updater.clone(), cx.peers.clone()).map_err(bad)?;
            Ok(job_json())
        }
        (Method::Post, ["desinstaller"]) => {
            let ask: Uninstall = body(request)?;
            distant::uninstall(ask.data).map_err(bad)?;
            Ok(job_json())
        }
        (Method::Get, ["tache"]) => Ok(job_json()),
        (Method::Get, ["etat"]) => {
            let mut state = distant::state().map_err(remote)?;
            state["tunnel_port"] = super::tunnel::local_port().into();
            if state["installed"].as_bool() == Some(true) {
                super::key::refresh_copy_soon();
            }
            Ok(state)
        }
        (Method::Put, ["config"]) => {
            let config: RelayConfig = body(request)?;
            distant::set_config(&config).map_err(remote)?;
            Ok(json!({ "saved": true }))
        }
        (Method::Get, ["compte"]) => Ok(match super::account::local() {
            // Without the key: enough to check that a password is the same.
            Some(a) => json!({
                "pseudo": a.pseudo,
                "fingerprint": a.fingerprint,
                "salt": a.salt,
                "iterations": a.iterations,
                "set_at": a.set_at,
                "check": hex::decode(&a.key)
                    .map(|k| veldra_core::web_account::proof(&k, "veldra-verification"))
                    .unwrap_or_default(),
            }),
            None => serde_json::Value::Null,
        }),
        (Method::Put, ["compte"]) => {
            let account: veldra_core::web_account::WebAccount = body(request)?;
            super::account::keep(&account).map_err(|e| (400, e))?;
            Ok(json!({ "saved": true }))
        }
        (Method::Get, ["jeton-prepare"]) => {
            let token = super::find::prepared_token().map_err(|e| (500, e))?;
            Ok(json!({ "token": token }))
        }
        (Method::Post, ["trouver"]) => {
            let found = super::find::find().map_err(|e| (500, e))?;
            Ok(json!({ "found": found }))
        }
        (Method::Post, ["adopter"]) => {
            let value: serde_json::Value = body(request)?;
            let host = value["host"].as_str().unwrap_or_default();
            let config = super::find::adopt(host).map_err(remote)?;
            Ok(json!({ "configured": true, "host": config.host, "port": config.port }))
        }
        (Method::Get, ["alertes"]) => {
            serde_json::to_value(super::alerts::prefs()).map_err(|e| (500, e.to_string()))
        }
        (Method::Put, ["alertes"]) => {
            let prefs: super::alerts::Prefs = body(request)?;
            super::alerts::set_prefs(&prefs).map_err(|e| (500, e))?;
            Ok(json!({ "saved": true }))
        }
        (Method::Get, ["cle"]) => Ok(super::key::info()),
        (Method::Post, ["cle", "lire"]) => {
            let keys = distant::export_keys().map_err(remote)?;
            super::key::keep_copy(&keys);
            serde_json::to_value(keys).map_err(|e| (500, e.to_string()))
        }
        (Method::Put, ["cle"]) => {
            let value: serde_json::Value = body(request)?;
            let keys = if value["copie"].as_bool() == Some(true) {
                super::key::copy().ok_or((404, "Aucune copie de la clé sur ce PC.".to_owned()))?
            } else {
                serde_json::from_value::<veldra_core::server_key::ServerKeys>(value)
                    .map_err(|_| (400, "Sauvegarde illisible.".to_owned()))?
                    .checked()
                    .map_err(|e| (400, e.to_string()))?
            };
            distant::import_keys(&keys).map_err(remote)?;
            Ok(json!({ "done": true, "fingerprint": keys.fingerprint }))
        }
        (Method::Put, ["pageweb"]) => {
            let page: veldra_core::relay_settings::PageWeb = body(request)?;
            distant::set_web_page(&page).map_err(remote)?;
            Ok(json!({ "saved": true }))
        }
        (Method::Post, ["pageweb", "ouvrir"]) => {
            let url = distant::web_page_url().map_err(remote)?;
            Ok(json!({ "url": url }))
        }
        (Method::Delete, ["pageweb", "tunnel"]) => {
            super::tunnel::close();
            Ok(json!({ "closed": true }))
        }
        (Method::Get, ["journal"]) => {
            let text = distant::app_log().map_err(remote)?;
            Ok(json!({ "text": text }))
        }
        (Method::Post, ["action"]) => {
            let ask: Action = body(request)?;
            distant::action(&ask.action).map_err(remote)?;
            Ok(json!({ "done": true }))
        }
        (Method::Post, ["pare-feu"]) => {
            let ports: distant::FirewallPorts = body(request)?;
            distant::open_firewall(&ports).map_err(remote)
        }
        (Method::Post, ["torznab"]) => {
            let ask: Action = body(request)?;
            distant::torznab(&ask.action).map_err(remote)
        }
        _ => Err((404, "Route inconnue.".into())),
    }
}

fn job_json() -> serde_json::Value {
    json!({ "job": distant::job() })
}

fn list_json() -> serde_json::Value {
    let saved = super::list();
    let connections: Vec<_> = saved
        .connections
        .iter()
        .map(|c| {
            json!({
                "id": c.id,
                "name": c.name,
                "type": c.kind_choice,
                "kind": c.kind,
                "host": c.host,
                "port": c.port,
                "username": c.username,
                "auth": c.auth,
                "fingerprint": c.fingerprint,
                "installed": c.installed,
                "last_ok": c.last_ok,
                "has_secret": super::has_secret(c),
            })
        })
        .collect();
    json!({
        "connections": connections,
        "active": saved.active,
        "job": distant::job(),
    })
}
