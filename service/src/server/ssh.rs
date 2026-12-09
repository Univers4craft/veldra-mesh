//! Connexion SSH au serveur de l'utilisateur (russh, sans OpenSSH installé).
//!
//! La clé du serveur est retenue à la première connexion (comme
//! `known_hosts`) ; si elle change ensuite, on refuse de se connecter tant
//! que l'utilisateur ne l'a pas acceptée dans Réglages › Serveur.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use russh::client::{self, Handle};
use russh::keys::{decode_secret_key, HashAlg, PrivateKeyWithHashAlg, PublicKeyOrCertificate};
use russh::{ChannelMsg, Disconnect};

use super::{Auth, Config, Secrets};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Connexion et identification comprises : au-delà, on abandonne au lieu
/// de laisser l'application attendre (et le serveur compter une connexion
/// restée sans identification, que sshd pénalise).
const LOGIN_TIMEOUT: Duration = Duration::from_secs(30);
/// Bloc envoyé à la fois (binaire du relais) : de quoi suivre la progression.
const CHUNK: usize = 256 * 1024;

/// Empreinte vue pendant la connexion, et celle qu'on attendait.
struct Checker {
    expected: Option<String>,
    seen: Arc<Mutex<Option<String>>>,
}

impl client::Handler for Checker {
    type Error = russh::Error;

    async fn check_server_key(
        &mut self,
        key: &PublicKeyOrCertificate,
    ) -> Result<bool, Self::Error> {
        let print = match key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.fingerprint(HashAlg::Sha256),
            PublicKeyOrCertificate::Certificate(cert) => {
                cert.public_key().fingerprint(HashAlg::Sha256)
            }
        }
        .to_string();
        let ok = self.expected.as_ref().map_or(true, |e| *e == print);
        if let Ok(mut seen) = self.seen.lock() {
            *seen = Some(print);
        }
        Ok(ok)
    }
}

pub struct Session {
    handle: Handle<Checker>,
    /// Empreinte de la clé du serveur (`SHA256:…`).
    pub fingerprint: String,
}

/// Résultat d'une commande lancée sur le serveur.
pub struct Output {
    pub code: u32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == 0
    }

    /// Message d'erreur lisible : la ligne « ERREUR … » du script, sinon la
    /// fin de la sortie d'erreur.
    pub fn error(&self) -> String {
        let all = format!("{}\n{}", self.stdout, self.stderr);
        let lower = all.to_lowercase();
        if lower.contains("password has expired") || lower.contains("mot de passe a expiré") {
            return "Le mot de passe de ce compte a expiré (fréquent sur un VPS neuf) : \
                    connectez-vous une fois en SSH pour le changer, puis enregistrez le nouveau ici."
                .into();
        }
        if all.contains("GLIBC_") && all.contains("not found") {
            return "Ce serveur a une version de Linux trop ancienne pour le service de ce PC \
                    (glibc). Utilisez Debian 13 ou Ubuntu 24.04 (ou plus récent)."
                .into();
        }
        if let Some(line) = all.lines().find_map(|l| l.strip_prefix("ERREUR ")) {
            return line.trim().to_owned();
        }
        let tail: Vec<&str> = self.stderr.lines().rev().take(4).collect();
        let text = tail.into_iter().rev().collect::<Vec<_>>().join("\n");
        if text.trim().is_empty() {
            format!("La commande a échoué (code {}).", self.code)
        } else {
            text
        }
    }
}

/// Moteur réservé aux échanges avec le serveur (sessions SSH, conteneur en
/// connexion directe). Celui des torrents peut rester occupé longtemps
/// (lectures disque) : la réponse du serveur n'y était alors plus lue et
/// « Enregistrer et se connecter » attendait plusieurs minutes. Une session
/// doit être menée de bout en bout sur ce moteur-ci.
pub fn runtime() -> &'static tokio::runtime::Handle {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME
        .get_or_init(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("veldra-serveur")
                .enable_all()
                .build()
                .expect("moteur des connexions SSH")
        })
        .handle()
}

pub async fn connect(config: &Config, secrets: &Secrets) -> Result<Session, String> {
    tokio::time::timeout(LOGIN_TIMEOUT, login(config, secrets))
        .await
        .unwrap_or_else(|_| Err("Le serveur ne répond pas (délai dépassé).".into()))
}

async fn login(config: &Config, secrets: &Secrets) -> Result<Session, String> {
    let seen = Arc::new(Mutex::new(None));
    let checker = Checker {
        expected: (!config.fingerprint.is_empty()).then(|| config.fingerprint.clone()),
        seen: seen.clone(),
    };
    let ssh_config = Arc::new(client::Config {
        inactivity_timeout: Some(Duration::from_secs(120)),
        keepalive_interval: Some(Duration::from_secs(20)),
        ..Default::default()
    });
    let address = (config.host.as_str(), config.port);
    let connecting = client::connect(ssh_config, address, checker);
    let mut handle = match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
        Err(_) => return Err("Le serveur ne répond pas (délai dépassé).".into()),
        Ok(Ok(h)) => h,
        Ok(Err(e)) => {
            let print = seen.lock().ok().and_then(|s| s.clone());
            return Err(match print {
                Some(p) if !config.fingerprint.is_empty() && p != config.fingerprint => format!(
                    "La clé du serveur a changé ({p}). Si vous avez réinstallé le serveur, \
                     acceptez la nouvelle clé ; sinon, ne vous connectez pas."
                ),
                _ => connect_error(&e),
            });
        }
    };
    let fingerprint = seen.lock().ok().and_then(|s| s.clone()).unwrap_or_default();
    let user = config.username.clone();
    let accepted = match config.auth {
        Auth::Password => {
            let ok = handle
                .authenticate_password(user.clone(), secrets.password.clone())
                .await
                .map_err(|e| e.to_string())?
                .success();
            // Certains serveurs n'acceptent le mot de passe que par
            // « keyboard-interactive » (PAM) : on répond à leurs questions.
            ok || keyboard_interactive(&mut handle, &user, &secrets.password).await
        }
        Auth::Key => {
            let key = decode_secret_key(&secrets.key, secrets.passphrase.as_deref())
                .map_err(|_| "Clé SSH illisible ou phrase de passe incorrecte.".to_owned())?;
            let hash = handle
                .best_supported_rsa_hash()
                .await
                .map_err(|e| e.to_string())?
                .flatten();
            handle
                .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
                .await
                .map_err(|e| e.to_string())?
                .success()
        }
    };
    if !accepted {
        return Err("Le serveur refuse l'identifiant, le mot de passe ou la clé.".into());
    }
    Ok(Session {
        handle,
        fingerprint,
    })
}

/// Mot de passe donné en « keyboard-interactive » : chaque question cachée
/// (« Password: ») reçoit le mot de passe ; au plus trois tours.
async fn keyboard_interactive(handle: &mut Handle<Checker>, user: &str, password: &str) -> bool {
    use russh::client::KeyboardInteractiveAuthResponse as R;
    let Ok(mut reply) = handle
        .authenticate_keyboard_interactive_start(user.to_owned(), None)
        .await
    else {
        return false;
    };
    for _ in 0..3 {
        match reply {
            R::Success => return true,
            R::Failure { .. } => return false,
            R::InfoRequest { ref prompts, .. } => {
                let answers = prompts.iter().map(|_| password.to_owned()).collect();
                reply = match handle
                    .authenticate_keyboard_interactive_respond(answers)
                    .await
                {
                    Ok(r) => r,
                    Err(_) => return false,
                };
            }
        }
    }
    false
}

fn connect_error(e: &russh::Error) -> String {
    let text = e.to_string();
    if text.contains("refused") {
        "Connexion refusée : vérifiez l'adresse et le port SSH.".into()
    } else if text.contains("resolve") || text.contains("lookup") || text.contains("known") {
        "Adresse du serveur introuvable.".into()
    } else {
        format!("Connexion SSH impossible : {text}")
    }
}

impl Session {
    /// Lance `command`, envoie `input` sur son entrée puis attend la fin.
    /// `progress` reçoit le nombre d'octets déjà envoyés.
    pub async fn run(
        &self,
        command: &str,
        input: Option<&[u8]>,
        progress: &(dyn Fn(u64) + Sync),
    ) -> Result<Output, String> {
        let mut channel = self
            .handle
            .channel_open_session()
            .await
            .map_err(|e| format!("Session SSH refusée : {e}"))?;
        channel
            .exec(true, command)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(input) = input {
            let mut sent = 0u64;
            for chunk in input.chunks(CHUNK) {
                channel
                    .data(chunk)
                    .await
                    .map_err(|e| format!("Envoi interrompu : {e}"))?;
                sent += chunk.len() as u64;
                progress(sent);
            }
        }
        channel.eof().await.map_err(|e| e.to_string())?;
        let (mut out, mut err, mut code) = (Vec::new(), Vec::new(), None);
        while let Some(msg) = channel.wait().await {
            match msg {
                ChannelMsg::Data { ref data } => out.extend_from_slice(data),
                ChannelMsg::ExtendedData { ref data, ext: 1 } => err.extend_from_slice(data),
                ChannelMsg::ExitStatus { exit_status } => code = Some(exit_status),
                _ => {}
            }
        }
        Ok(Output {
            code: code.unwrap_or(255),
            stdout: String::from_utf8_lossy(&out).into_owned(),
            stderr: String::from_utf8_lossy(&err).into_owned(),
        })
    }

    /// Ouvre un tunnel vers `127.0.0.1:port` sur le serveur (« direct-tcpip »,
    /// comme `ssh -L`). `from` : port local d'où vient la connexion.
    pub async fn forward(
        &self,
        port: u16,
        from: u16,
    ) -> Result<russh::ChannelStream<client::Msg>, String> {
        let channel = self
            .handle
            .channel_open_direct_tcpip("127.0.0.1", u32::from(port), "127.0.0.1", u32::from(from))
            .await
            .map_err(|e| {
                format!(
                    "Le serveur SSH refuse le tunnel ({e}). Vérifiez que « AllowTcpForwarding » \
                     n'est pas à « no » dans /etc/ssh/sshd_config."
                )
            })?;
        Ok(channel.into_stream())
    }

    /// La connexion est-elle encore ouverte ?
    pub fn alive(&self) -> bool {
        !self.handle.is_closed()
    }

    pub async fn close(self) {
        let _ = self
            .handle
            .disconnect(Disconnect::ByApplication, "", "fr")
            .await;
    }
}
