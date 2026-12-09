//! API locale entre le client graphique et le service d'arrière-plan.
//!
//! Le service exige un jeton aléatoire, rangé dans un fichier lisible par le
//! seul utilisateur. Un autre compte du PC, ou une page web, ne peut donc pas
//! interroger le service. Il écoute sur toutes les cartes réseau
//! (`listen_address`) pour que Prowlarr (dans Docker, sur un NAS) joigne
//! l'API Torznab, mais toute demande qui ne vient pas de 127.0.0.1 est
//! refusée, sauf la recherche Torznab (clé à part, réseau local seulement).
//!
//! Avant d'envoyer le jeton, le client vérifie que c'est bien le service qui
//! écoute (voir `CHALLENGE_PATH`) : un autre programme qui aurait pris le
//! port pendant que le service était arrêté ne reçoit donc jamais le jeton.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::time::Duration;

use hkdf::Hkdf;
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::{fsutil, paths};

/// Port fixe : il garantit aussi qu'un seul service tourne à la fois.
pub const PORT: u16 = 47_811;
pub const STATUS_PATH: &str = "/v1/status";
/// Défi que le service relève sans jeton : `?n=<32 hexadécimaux>`, réponse
/// `{"preuve": …}` (voir `challenge_answer`).
pub const CHALLENGE_PATH: &str = "/v1/defi";
/// Réponse de l'API pendant le démarrage du service (avant qu'il soit prêt).
pub const STARTING: &str = "Le service démarre…";

/// Adresse où le client joint le service (toujours sur ce PC).
pub fn address() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT)
}

/// Adresse d'écoute du service : toutes les cartes, pour l'API Torznab
/// depuis le réseau local. Le reste de l'API ne répond qu'à 127.0.0.1.
pub fn listen_address() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, PORT)
}

/// État du réseau tel que l'affiche le panneau « Réseau et activité ».
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct NetStatus {
    /// « connexion », « connecte » ou « hors_ligne ».
    pub state: String,
    /// Nœuds DHT connus dans la table de routage.
    pub dht_nodes: u32,
    /// Estimation de la taille du réseau DHT mondial.
    pub dht_size: u64,
    /// Adresses annoncées au point de rendez-vous du jour (DHT). Certaines
    /// sont d'anciennes annonces ou des PC injoignables : ce n'est pas le
    /// nombre de personnes en ligne (voir `online`).
    pub peers: u32,
    /// Utilisateurs d'autres PC en ligne en ce moment (présence récente),
    /// comme sur la page « Maillage ». Rempli par l'API locale.
    #[serde(default)]
    pub online: u32,
    /// Vrai si les autres nœuds ne peuvent pas nous joindre (box, pare-feu).
    pub firewalled: bool,
    pub download_bps: u64,
    pub upload_bps: u64,
    pub uptime_secs: u64,
    pub version: String,
    /// Numéro de compilation du service (voir `release::current_build`).
    #[serde(default)]
    pub build: u64,
    /// Ouverture des ports par la box : « desactive », « recherche »,
    /// « ouvert » ou « echec ».
    #[serde(default)]
    pub upnp: String,
    /// Raison d'un échec de l'ouverture automatique, à afficher tel quel.
    #[serde(default)]
    pub upnp_detail: String,
    /// Nombre de vos partages qu'un autre utilisateur attend.
    #[serde(default)]
    pub wanted_shares: u32,
    /// Pairs joints par Iroh en ce moment.
    #[serde(default)]
    pub iroh_peers: u32,
    /// Dont ceux qui ne passent que par un relais (box fermée, CGNAT).
    #[serde(default)]
    pub iroh_relayed: u32,
    /// Ce PC sert de relais Iroh aux autres.
    #[serde(default)]
    pub iroh_relay: bool,
    /// Mémoire utilisée par le service, en octets (Linux ; 0 = inconnue).
    #[serde(default)]
    pub memory_bytes: u64,
}

/// Réponse au défi `nonce` : seul qui connaît le jeton peut la calculer, et
/// elle ne révèle rien du jeton.
pub fn challenge_answer(token: &str, nonce: &str) -> String {
    let mut out = [0u8; 32];
    Hkdf::<Sha256>::new(Some(b"veldra-mesh api locale v1"), token.as_bytes())
        .expand(format!("defi:{nonce}").as_bytes(), &mut out)
        .expect("32 octets sont dans les limites de HKDF");
    hex::encode(out)
}

/// Défi valide : 32 caractères hexadécimaux.
pub fn is_nonce(nonce: &str) -> bool {
    nonce.len() == 32 && nonce.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Serialize, Deserialize)]
pub struct ChallengeReply {
    #[serde(rename = "preuve")]
    pub proof: String,
}

/// Lit le jeton, ou le crée au premier lancement du service.
pub fn load_or_create_token() -> std::io::Result<String> {
    if let Ok(token) = read_token() {
        return Ok(token);
    }
    let mut bytes = [0u8; 32];
    OsRng.fill_bytes(&mut bytes);
    let token = hex::encode(bytes);
    fsutil::write_private(&paths::api_token_file(), token.as_bytes())?;
    Ok(token)
}

pub fn read_token() -> std::io::Result<String> {
    let token = std::fs::read_to_string(paths::api_token_file())?;
    Ok(token.trim().to_owned())
}

#[derive(Debug)]
pub enum ClientError {
    /// Le service ne répond pas : arrêté ou pas encore installé.
    Unreachable,
    /// Le service est joignable mais n'a pas répondu à temps : il travaille
    /// (gros import). Ce n'est pas un arrêt : ne jamais le relancer pour ça.
    Busy,
    /// Réponse inattendue.
    Protocol,
    /// Le service a refusé la demande, avec un message pour l'utilisateur.
    Refused(String),
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ClientError::Unreachable => f.write_str("Le service d'arrière-plan ne répond pas."),
            ClientError::Busy => f.write_str(BUSY),
            ClientError::Protocol => f.write_str("Réponse inattendue du service."),
            ClientError::Refused(m) if !m.is_empty() => f.write_str(m),
            ClientError::Refused(_) => f.write_str("Demande refusée par le service."),
        }
    }
}

/// Service joignable mais trop occupé pour répondre à temps.
pub const BUSY: &str = "Le service est très occupé (import en cours)…";

/// Demande l'état du réseau au service.
pub fn fetch_status() -> Result<NetStatus, ClientError> {
    let body = request("GET", STATUS_PATH, None)?;
    serde_json::from_slice(&body).map_err(|_| ClientError::Protocol)
}

/// Délai de réponse habituel du service.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10);

/// Appel générique : renvoie le corps JSON de la réponse.
pub fn request(method: &str, path: &str, body: Option<&[u8]>) -> Result<Vec<u8>, ClientError> {
    request_with_timeout(method, path, body, DEFAULT_TIMEOUT).map(|(_, payload)| payload)
}

/// Comme `request`, avec un autre délai, et le type (`Content-Type`) de la
/// réponse en plus de son corps : pour les fichiers de la Boutique.
pub fn request_with_timeout(
    method: &str,
    path: &str,
    body: Option<&[u8]>,
    timeout: Duration,
) -> Result<(String, Vec<u8>), ClientError> {
    let token = read_token().map_err(|_| ClientError::Unreachable)?;
    check_server(&token)?;
    let (head, payload) = send(
        method,
        path,
        Some(&token),
        body.unwrap_or_default(),
        timeout,
    )?;
    Ok((header(&head, "content-type"), payload))
}

/// Morceau d'un fichier téléchargé (lecture pendant le téléchargement) :
/// type, plage servie (`Content-Range`) et octets.
pub fn request_range(
    path: &str,
    timeout: Duration,
) -> Result<(String, String, Vec<u8>), ClientError> {
    let token = read_token().map_err(|_| ClientError::Unreachable)?;
    check_server(&token)?;
    let (head, payload) = send("GET", path, Some(&token), &[], timeout)?;
    Ok((
        header(&head, "content-type"),
        header(&head, "content-range"),
        payload,
    ))
}

/// Valeur d'un en-tête de la réponse (vide s'il manque).
fn header(head: &str, name: &str) -> String {
    head.lines()
        .filter_map(|l| l.split_once(':'))
        .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_default()
}

/// Délai de réponse au défi : le service y répond sans attendre ses autres
/// demandes.
const CHALLENGE_TIMEOUT: Duration = Duration::from_secs(3);

/// Vérifie que le programme qui écoute sur le port connaît le jeton, sans
/// le lui donner. Sinon le jeton n'est pas envoyé.
fn check_server(token: &str) -> Result<(), ClientError> {
    let mut nonce = [0u8; 16];
    OsRng.fill_bytes(&mut nonce);
    let nonce = hex::encode(nonce);
    let path = format!("{CHALLENGE_PATH}?n={nonce}");
    let (_, payload) = send("GET", &path, None, &[], CHALLENGE_TIMEOUT).map_err(|e| match e {
        ClientError::Unreachable => ClientError::Unreachable,
        ClientError::Busy => ClientError::Busy,
        _ => ClientError::Protocol,
    })?;
    let reply: ChallengeReply =
        serde_json::from_slice(&payload).map_err(|_| ClientError::Protocol)?;
    if constant_time_eq(&reply.proof, &challenge_answer(token, &nonce)) {
        Ok(())
    } else {
        Err(ClientError::Protocol)
    }
}

pub fn constant_time_eq(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

/// Requête HTTP/1.0 minimale : le service est local, inutile d'embarquer un
/// client HTTP complet. Sans `token`, la requête part sans jeton (défi).
fn send(
    method: &str,
    path: &str,
    token: Option<&str>,
    body: &[u8],
    timeout: Duration,
) -> Result<(String, Vec<u8>), ClientError> {
    // Renvoie les en-têtes bruts et le corps.
    let mut stream = TcpStream::connect_timeout(&address().into(), Duration::from_millis(800))
        .map_err(|_| ClientError::Unreachable)?;
    stream.set_read_timeout(Some(timeout)).ok();
    let auth = token
        .map(|t| format!("Authorization: Bearer {t}\r\n"))
        .unwrap_or_default();
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n{auth}\
         Content-Type: application/json\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    stream
        .write_all(head.as_bytes())
        .and_then(|_| stream.write_all(body))
        .map_err(|_| ClientError::Unreachable)?;

    let mut raw = Vec::new();
    if let Err(e) = stream.read_to_end(&mut raw) {
        return Err(match e.kind() {
            std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => ClientError::Busy,
            _ => ClientError::Protocol,
        });
    }
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or(ClientError::Protocol)?;
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let payload = raw[split + 4..].to_vec();
    let code = raw
        .get(9..12)
        .and_then(|c| std::str::from_utf8(c).ok())
        .and_then(|c| c.parse::<u16>().ok());
    match code {
        Some(200) => Ok((head, payload)),
        Some(_) => Err(ClientError::Refused(
            serde_json::from_slice::<ApiError>(&payload)
                .map(|e| e.error)
                .unwrap_or_default(),
        )),
        None => Err(ClientError::Protocol),
    }
}

/// Corps d'une réponse d'erreur du service.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct ApiError {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_response_depends_on_token_and_challenge() {
        let nonce = "0123456789abcdef0123456789abcdef";
        let answer = challenge_answer("jeton", nonce);
        assert_eq!(answer, challenge_answer("jeton", nonce));
        assert_ne!(answer, challenge_answer("autre", nonce));
        assert_ne!(answer, challenge_answer("jeton", &"f".repeat(32)));
        assert!(!answer.contains("jeton"));
        assert!(is_nonce(nonce));
        assert!(!is_nonce("xyz"));
        assert!(!is_nonce(&"g".repeat(32)));
    }
}
