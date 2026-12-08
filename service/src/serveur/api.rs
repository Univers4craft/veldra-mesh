//! Routes `/v1/serveur` de l'API locale (Réglages › Serveur).
//!
//! - `GET /v1/serveur` : serveur enregistré (sans secret) et tâche en cours.
//! - `PUT /v1/serveur` : enregistre `{kind?, host, port, username, auth, password?, key?, passphrase?, token?}`.
//!   `kind` vaut `ssh` (défaut) ou `direct` (conteneur Docker : `token` au lieu de SSH).
//! - `DELETE /v1/serveur` : oublie le serveur et ses secrets (le relais reste).
//! - `POST /v1/serveur/tester` : connexion SSH, système et empreinte.
//! - `POST /v1/serveur/confiance` : accepte la nouvelle clé du serveur.
//! - `POST /v1/serveur/installer` : installe ou met à jour le relais (tâche).
//! - `POST /v1/serveur/desinstaller` : `{donnees}` (tâche).
//! - `GET /v1/serveur/tache` : avancement de la tâche.
//! - `GET /v1/serveur/etat` : état du relais.
//! - `PUT /v1/serveur/config` : réglages du relais, puis relance.
//! - `GET /v1/serveur/journal` : fin du journal du relais.
//! - `POST /v1/serveur/action` : `{action}` demarrer, arreter, redemarrer,
//!   seance (veille des disques).
//! - `POST /v1/serveur/torznab` : `{action}` etat, cle, lan-oui, lan-non (Torznab du relais).

use std::sync::Arc;

use serde::Deserialize;
use serde_json::json;
use tiny_http::{Method, Request};

use super::{distant, Auth, Config, Kind, NewSecrets};
use crate::api::{body, Reply};
use crate::peers::PeerList;
use crate::relais::RelayConfig;
use crate::update::Updater;

#[derive(Deserialize)]
struct Save {
    #[serde(default)]
    kind: Kind,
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
    donnees: bool,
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
        (Method::Get, [""]) => Ok(config_json()),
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
            let direct = save.kind == Kind::Direct;
            let config = Config {
                kind: save.kind,
                host: super::clean_host(&save.host).map_err(bad)?,
                port: save.port,
                username: if direct {
                    String::new()
                } else {
                    super::clean_username(&save.username).map_err(bad)?
                },
                auth: save.auth,
                fingerprint: String::new(),
                installed: direct,
            };
            if direct {
                // Pas de secret SSH pour un conteneur, seulement le jeton.
                let secrets = NewSecrets {
                    token: save.token.map(|t| t.trim().to_owned()),
                    password: None,
                    key: None,
                    passphrase: None,
                };
                super::save(config, secrets).map_err(bad)?;
                return Ok(config_json());
            }
            let secrets = NewSecrets {
                token: None,
                password: save.password,
                key: save
                    .key
                    .map(|k| k.trim().to_owned() + "\n")
                    .filter(|k| k.len() > 1),
                passphrase: save.passphrase,
            };
            super::save(config, secrets).map_err(bad)?;
            Ok(config_json())
        }
        (Method::Delete, [""]) => {
            super::forget().map_err(bad)?;
            Ok(json!({ "configured": false }))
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
            distant::uninstall(ask.donnees).map_err(bad)?;
            Ok(job_json())
        }
        (Method::Get, ["tache"]) => Ok(job_json()),
        (Method::Get, ["etat"]) => distant::state().map_err(remote),
        (Method::Put, ["config"]) => {
            let config: RelayConfig = body(request)?;
            distant::set_config(&config).map_err(remote)?;
            Ok(json!({ "saved": true }))
        }
        (Method::Get, ["journal"]) => {
            let text = distant::journal().map_err(remote)?;
            Ok(json!({ "text": text }))
        }
        (Method::Post, ["action"]) => {
            let ask: Action = body(request)?;
            distant::action(&ask.action).map_err(remote)?;
            Ok(json!({ "done": true }))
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

fn config_json() -> serde_json::Value {
    match super::load() {
        Some(c) => json!({
            "configured": true,
            "kind": c.kind,
            "host": c.host,
            "port": c.port,
            "username": c.username,
            "auth": c.auth,
            "fingerprint": c.fingerprint,
            "installed": c.installed,
            "has_secret": super::has_secret(&c),
            "job": distant::job(),
        }),
        None => json!({ "configured": false, "job": distant::job() }),
    }
}
