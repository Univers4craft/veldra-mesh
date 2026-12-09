//! Installation en un clic d'un conteneur (NAS, Docker) : l'application
//! prépare le jeton de la connexion directe et le glisse dans le fichier
//! d'installation (`VELDRA_JETON`), puis retrouve le conteneur toute seule
//! sur le réseau local : port 47820 ouvert, et réponse signée avec ce jeton.
//! Rien à recopier, et un autre conteneur du réseau ne répond pas.
//!
//! Le jeton préparé reste dans le trousseau du système jusqu'à ce que la
//! connexion soit enregistrée ; il devient alors le jeton de ce serveur.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};
use serde::Serialize;
use serde_json::Value;
#[cfg(test)]
use veldra_core::compte_web::WebAccount;
use veldra_core::keychain::Keychain;
use veldra_core::secrets::SecretStore;

use super::{Auth, Config, Kind, NewSecrets};
use crate::direct::DEFAULT_PORT;

const SECRET_PREPARED: &str = "serveur:jeton-prepare";
/// Attente d'une réponse au port 47820 pendant le balayage.
const KNOCK: Duration = Duration::from_millis(500);
/// Adresses essayées en même temps.
const AT_ONCE: usize = 64;

/// Jeton à glisser dans le fichier d'installation (créé une fois, puis
/// le même tant que la connexion n'est pas enregistrée).
pub fn prepared_token() -> Result<String, String> {
    if let Some(t) = Keychain
        .get(SECRET_PREPARED)
        .map_err(|e| e.to_string())?
        .filter(|t| crate::direct::valid_token(t))
    {
        return Ok(t);
    }
    use rand_core::{OsRng, RngCore};
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let t = hex::encode(bytes);
    Keychain
        .set(SECRET_PREPARED, &t)
        .map_err(|e| e.to_string())?;
    Ok(t)
}

/// Un conteneur trouvé sur le réseau local.
#[derive(Debug, Clone, Serialize)]
pub struct Found {
    pub host: String,
    pub port: u16,
    /// Il répond au jeton préparé : connexion sans rien recopier.
    pub ready: bool,
    pub platform: String,
    pub version: String,
}

/// Réseaux /24 des cartes de ce PC (adresses privées seulement).
fn subnets() -> Vec<[u8; 3]> {
    let mut out: Vec<[u8; 3]> = NetworkInterface::show()
        .unwrap_or_default()
        .into_iter()
        .flat_map(|card| card.addr)
        .filter_map(|a| match a {
            Addr::V4(v4) if v4.ip.is_private() => {
                let [a, b, c, _] = v4.ip.octets();
                Some([a, b, c])
            }
            _ => None,
        })
        .collect();
    out.sort_unstable();
    out.dedup();
    // Réseaux internes de Docker sur ce PC : jamais un NAS.
    out.retain(|n| !(n[0] == 172 && (17..=31).contains(&n[1])));
    out.truncate(4);
    out
}

/// Adresses du réseau local où le port 47820 répond.
async fn knock_all(subnets: &[[u8; 3]]) -> Vec<Ipv4Addr> {
    use futures::stream::{self, StreamExt};
    let all = subnets
        .iter()
        .flat_map(|[a, b, c]| (1..=254u8).map(move |d| Ipv4Addr::new(*a, *b, *c, d)));
    stream::iter(all)
        .map(|ip| async move {
            let addr = SocketAddr::new(IpAddr::V4(ip), DEFAULT_PORT);
            matches!(
                tokio::time::timeout(KNOCK, tokio::net::TcpStream::connect(addr)).await,
                Ok(Ok(_))
            )
            .then_some(ip)
        })
        .buffer_unordered(AT_ONCE)
        .filter_map(|ip| async move { ip })
        .collect()
        .await
}

fn config_for(host: &str) -> Config {
    Config {
        id: String::new(),
        name: String::new(),
        kind_choice: super::Type::Docker,
        last_ok: None,
        kind: Kind::Direct,
        host: host.to_owned(),
        port: DEFAULT_PORT,
        username: String::new(),
        auth: Auth::Password,
        fingerprint: String::new(),
        installed: true,
    }
}

fn describe(host: &str, state: Option<&Value>) -> Found {
    let version = state
        .and_then(|s| {
            s["maj"]["serveur_version"]
                .as_str()
                .filter(|v| !v.is_empty())
                .or_else(|| s["status"]["version"].as_str())
        })
        .unwrap_or_default();
    Found {
        host: host.to_owned(),
        port: DEFAULT_PORT,
        ready: state.is_some(),
        platform: state
            .and_then(|s| s["platform"].as_str())
            .unwrap_or_default()
            .to_owned(),
        version: version.to_owned(),
    }
}

/// Cherche les conteneurs Veldra Mesh du réseau local (quelques secondes).
pub fn find() -> Result<Vec<Found>, String> {
    let token = prepared_token()?;
    let rt = super::ssh::runtime();
    let open = rt.block_on(knock_all(&subnets()));
    let mut found: Vec<Found> = open
        .into_iter()
        .map(|ip| {
            let host = ip.to_string();
            let state =
                super::direct::call_with_token(rt, &config_for(&host), &token, "GET", "etat", None)
                    .ok();
            describe(&host, state.as_ref())
        })
        .collect();
    found.sort_by_key(|f| (!f.ready, f.host.clone()));
    Ok(found)
}

/// Enregistre le conteneur trouvé, avec le jeton préparé.
pub fn adopt(host: &str) -> Result<Config, String> {
    let ip: IpAddr = host.parse().map_err(|_| "Adresse invalide.".to_owned())?;
    if !crate::direct::local_address(ip) {
        return Err("Adresse hors du réseau local.".into());
    }
    let token = prepared_token()?;
    let mut config = config_for(&ip.to_string());
    super::direct::call_with_token(super::ssh::runtime(), &config, &token, "GET", "etat", None)?;
    // Déjà enregistré (même adresse, même port) : on met à jour cette connexion.
    if let Some(known) = super::list()
        .connections
        .into_iter()
        .find(|c| c.kind == Kind::Direct && c.host == config.host && c.port == config.port)
    {
        config.id = known.id;
        config.name = known.name;
        config.kind_choice = known.kind_choice;
    } else {
        config.name = super::clean_name("", &config.host);
    }
    let saved = super::save(
        config,
        NewSecrets {
            token: Some(token),
            password: None,
            key: None,
            passphrase: None,
        },
    )?;
    let _ = Keychain.delete(SECRET_PREPARED);
    super::set_active(Some(&saved.id))?;
    super::mark_ok(&saved.id);
    Ok(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn description_du_conteneur() {
        let s = json!({ "platform": "linux-aarch64", "maj": { "serveur_version": "1.4.0" } });
        let f = describe("192.168.1.20", Some(&s));
        assert!(f.ready);
        assert_eq!(
            (f.platform.as_str(), f.version.as_str()),
            ("linux-aarch64", "1.4.0")
        );
        let other = describe("192.168.1.21", None);
        assert!(!other.ready);
    }
}

/// Essai réel contre un conteneur local (`VELDRA_TEST_JETON`, port 47820) :
/// le conteneur est trouvé, puis reçoit le compte de la page web.
#[cfg(test)]
mod live {
    use super::*;

    #[test]
    #[ignore = "demande un conteneur lancé sur ce PC"]
    fn compte_envoye_au_conteneur() {
        let token = std::env::var("VELDRA_TEST_JETON").expect("VELDRA_TEST_JETON");
        let password =
            std::env::var("VELDRA_TEST_MDP").unwrap_or_else(|_| "un mot de passe".into());
        let rt = tokio::runtime::Runtime::new().unwrap();
        let config = config_for("127.0.0.1");
        let state = super::super::direct::call_with_token(
            rt.handle(),
            &config,
            &token,
            "GET",
            "etat",
            None,
        )
        .expect("état du conteneur");
        assert_eq!(state["page_web"], 47821);
        let account = WebAccount::new("damien", "7F3A·C2D9", &password, 1);
        let json = serde_json::to_vec(&account).unwrap();
        let sealed = veldra_core::cle_serveur::seal_bytes_for_transport(&json, &token).unwrap();
        let body = serde_json::to_vec(&sealed).unwrap();
        super::super::direct::call_with_token(
            rt.handle(),
            &config,
            &token,
            "PUT",
            "compte",
            Some(&body),
        )
        .expect("compte reçu");
        let state = super::super::direct::call_with_token(
            rt.handle(),
            &config,
            &token,
            "GET",
            "etat",
            None,
        )
        .unwrap();
        assert_eq!(state["compte_web"]["pseudo"], "damien");
        assert!(state["compte_web"].get("key").is_none());
    }
}
