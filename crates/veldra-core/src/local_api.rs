//! API locale entre le client graphique et le service d'arrière-plan.
//!
//! Le service écoute uniquement sur 127.0.0.1 et exige un jeton aléatoire,
//! rangé dans un fichier lisible par le seul utilisateur. Un autre compte du
//! PC, ou une page web, ne peut donc pas interroger le service.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
use std::time::Duration;

use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};

use crate::{fsutil, paths};

/// Port fixe : il garantit aussi qu'un seul service tourne à la fois.
pub const PORT: u16 = 47_811;
pub const STATUS_PATH: &str = "/v1/status";
/// Réponse de l'API pendant le démarrage du service (avant qu'il soit prêt).
pub const STARTING: &str = "Le service démarre…";

pub fn address() -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::LOCALHOST, PORT)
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
    let (head, payload) = send(method, path, &token, body.unwrap_or_default(), timeout)?;
    Ok((header(&head, "content-type"), payload))
}

/// Morceau d'un fichier téléchargé (lecture pendant le téléchargement) :
/// type, plage servie (`Content-Range`) et octets.
pub fn request_range(
    path: &str,
    timeout: Duration,
) -> Result<(String, String, Vec<u8>), ClientError> {
    let token = read_token().map_err(|_| ClientError::Unreachable)?;
    let (head, payload) = send("GET", path, &token, &[], timeout)?;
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

/// Requête HTTP/1.0 minimale : le service est local, inutile d'embarquer un
/// client HTTP complet.
fn send(
    method: &str,
    path: &str,
    token: &str,
    body: &[u8],
    timeout: Duration,
) -> Result<(String, Vec<u8>), ClientError> {
    // Renvoie les en-têtes bruts et le corps.
    let mut stream = TcpStream::connect_timeout(&address().into(), Duration::from_millis(800))
        .map_err(|_| ClientError::Unreachable)?;
    stream.set_read_timeout(Some(timeout)).ok();
    let head = format!(
        "{method} {path} HTTP/1.0\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {token}\r\n\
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
