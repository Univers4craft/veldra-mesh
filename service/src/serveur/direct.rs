//! Côté application de la connexion directe : demandes signées au conteneur
//! Docker (voir `crate::direct`). Le conteneur n'est joint que sur une
//! adresse du réseau local ; le jeton ne quitte jamais ce PC.

use std::net::{SocketAddr, ToSocketAddrs};
use std::time::Duration;

use serde_json::Value;

use super::Config;
use crate::direct::{self, H_DATE, H_NONCE, H_SIGNATURE, PREFIX};

const TIMEOUT: Duration = Duration::from_secs(20);
/// Taille maximale d'une réponse.
const MAX_REPLY: usize = 4 * 1024 * 1024;

/// Adresse du conteneur, seulement si elle est sur le réseau local.
fn address(config: &Config) -> Result<SocketAddr, String> {
    let all: Vec<SocketAddr> = (config.host.as_str(), config.port)
        .to_socket_addrs()
        .map_err(|_| format!("Adresse introuvable : {}.", config.host))?
        .collect();
    all.iter()
        .copied()
        .find(|a| direct::local_address(a.ip()))
        .ok_or_else(|| {
            "La connexion directe ne sort pas du réseau local : donnez l'adresse locale du NAS \
             (192.168…, 10…, 172.16-31…) ou son adresse Tailscale (100.64…)."
                .into()
        })
}

/// Une demande au conteneur ; renvoie le JSON de la réponse.
pub fn call(
    rt: &tokio::runtime::Handle,
    config: &Config,
    method: &str,
    route: &str,
    body: Option<&[u8]>,
) -> Result<Value, String> {
    call_with(rt, config, &super::token(config)?, method, route, body)
}

/// Comme [`call`], avec un jeton donné (conteneur pas encore enregistré).
pub fn call_with_token(
    rt: &tokio::runtime::Handle,
    config: &Config,
    token: &str,
    method: &str,
    route: &str,
    body: Option<&[u8]>,
) -> Result<Value, String> {
    call_with(rt, config, token, method, route, body)
}

fn call_with(
    rt: &tokio::runtime::Handle,
    config: &Config,
    token: &str,
    method: &str,
    route: &str,
    body: Option<&[u8]>,
) -> Result<Value, String> {
    let addr = address(config)?;
    let path = format!("{PREFIX}/{route}");
    let body = body.unwrap_or_default().to_vec();
    let date = direct::now();
    let nonce = direct::new_nonce();
    let signature = direct::sign_request(token, method, &path, date, &nonce, &body);
    let client = reqwest::Client::builder()
        .no_proxy()
        .timeout(TIMEOUT)
        .build()
        .map_err(|e| e.to_string())?;
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|e| e.to_string())?;
    let request = client
        .request(method, format!("http://{addr}{path}"))
        .header(H_DATE, date.to_string())
        .header(H_NONCE, &nonce)
        .header(H_SIGNATURE, signature)
        .header("Content-Type", "application/json")
        .body(body);
    let (status, signed, raw) = rt.block_on(async move {
        let mut resp = request.send().await.map_err(|e| {
            if e.is_timeout() {
                "Le conteneur ne répond pas (délai dépassé).".to_owned()
            } else {
                format!(
                    "Conteneur injoignable sur {addr} : est-il lancé, et le port {} publié ?",
                    addr.port()
                )
            }
        })?;
        let status = resp.status().as_u16();
        let signed = resp
            .headers()
            .get(H_SIGNATURE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut raw = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
            raw.extend_from_slice(&chunk);
            if raw.len() > MAX_REPLY {
                return Err("Réponse du conteneur trop lourde.".to_owned());
            }
        }
        Ok::<_, String>((status, signed, raw))
    })?;
    let genuine = signed.is_some_and(|s| {
        direct::same(
            &s.to_ascii_lowercase(),
            &direct::sign_response(token, &nonce, status, &raw),
        )
    });
    let value: Option<Value> = serde_json::from_slice(&raw).ok();
    let message = value
        .as_ref()
        .and_then(|v| v["error"].as_str())
        .map(str::to_owned);
    match (genuine, status) {
        (true, 200..=299) => value.ok_or_else(|| "Réponse illisible du conteneur.".into()),
        (true, _) => Err(message.unwrap_or_else(|| format!("Erreur {status} du conteneur."))),
        (false, 403) => Err("Le conteneur refuse cette adresse (réseau local seulement).".into()),
        (false, 401) => Err(format!(
            "Le conteneur refuse la demande : {}",
            message.unwrap_or_else(|| "jeton invalide.".into())
        )),
        (false, _) => Err(
            "Réponse non signée : ce n'est pas un conteneur Veldra Mesh, ou le jeton est faux."
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::serveur::{Auth, Kind};

    fn config(host: &str) -> Config {
        Config {
            id: "c1".into(),
            name: String::new(),
            kind_choice: Default::default(),
            last_ok: None,
            kind: Kind::Direct,
            host: host.into(),
            port: direct::DEFAULT_PORT,
            username: String::new(),
            auth: Auth::Password,
            fingerprint: String::new(),
            installed: true,
        }
    }

    #[test]
    fn only_local_addresses_are_dialed() {
        assert!(address(&config("192.168.1.30")).is_ok());
        assert!(address(&config("100.100.1.2")).is_ok());
        assert!(address(&config("localhost")).is_ok());
        assert!(address(&config("8.8.8.8")).is_err());
        assert!(address(&config("2001:db8::1")).is_err());
    }

    /// Essai réel contre un conteneur lancé à la main :
    /// VELDRA_TEST_DIRECT=hôte:port VELDRA_TEST_JETON=… \
    /// cargo test -p veldrad -- --ignored vrai_conteneur --nocapture
    #[test]
    #[ignore]
    fn vrai_conteneur() {
        let target = std::env::var("VELDRA_TEST_DIRECT").expect("VELDRA_TEST_DIRECT");
        let token = std::env::var("VELDRA_TEST_JETON").expect("VELDRA_TEST_JETON");
        let (host, port) = target.rsplit_once(':').unwrap();
        let mut c = config(host);
        c.port = port.parse().unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let rt = runtime.handle();
        let state = call_with(rt, &c, &token, "GET", "etat", None).unwrap();
        println!("état : {state}");
        assert_eq!(state["mode"], "docker");
        let journal = call_with(rt, &c, &token, "GET", "journal", None).unwrap();
        println!("journal : {}", journal["text"]);
        let wrong = "0".repeat(64);
        let err = call_with(rt, &c, &wrong, "GET", "etat", None).unwrap_err();
        println!("mauvais jeton : {err}");
        assert!(err.contains("Jeton invalide"), "{err}");
        let mut relay: crate::relais::RelayConfig =
            serde_json::from_value(state["config"].clone()).unwrap();
        relay.cache_limit_mb = 2048;
        if let Some(folder) = state["folders"].as_array().and_then(|f| f.first()) {
            relay.shares = Some(vec![serde_json::from_value(serde_json::json!({
                "path": folder["path"], "category": "film"
            }))
            .unwrap()]);
        }
        let body = serde_json::to_vec(&relay).unwrap();
        call_with(rt, &c, &token, "PUT", "config", Some(&body)).unwrap();
        // Le conteneur redémarre le service : on attend qu'il réponde.
        let mut after = None;
        for _ in 0..60 {
            std::thread::sleep(Duration::from_secs(2));
            if let Ok(s) = call_with(rt, &c, &token, "GET", "etat", None) {
                if s["status"].is_object() {
                    after = Some(s);
                    break;
                }
            }
        }
        let after = after.expect("le conteneur n'est pas revenu");
        println!("après : {}", after["config"]);
        assert_eq!(after["config"]["cache_limit_mb"], 2048);
    }
}
