//! Tunnel SSH vers la page web d'un serveur joint par SSH (VPS…).
//!
//! La page web du serveur n'écoute alors que sur le serveur lui-même
//! (127.0.0.1) : rien n'est ouvert sur Internet. L'application ouvre ici un
//! port sur ce PC (127.0.0.1 seulement, 47821 si libre) et fait passer
//! chaque connexion du navigateur dans la connexion SSH, chiffrée, comme
//! `ssh -L 47821:127.0.0.1:47821`. Le lien à ouvrir est donc
//! `http://localhost:47821`.
//!
//! Le tunnel reste ouvert tant que le service tourne ; la session SSH est
//! rouverte toute seule si elle tombe. Il se ferme quand la page web est
//! coupée ou que le serveur enregistré change.

use std::sync::{Arc, Mutex};

use tokio::net::TcpListener;
#[cfg(test)]
use tokio::net::TcpStream;
use tokio::sync::Mutex as AsyncMutex;

use super::ssh::{self, Session};
use super::Config;

struct Tunnel {
    /// Serveur (hôte, port SSH, identifiant) et port de la page sur lui.
    target: (String, u16, String, u16),
    local_port: u16,
    stop: tokio::sync::watch::Sender<bool>,
}

static TUNNEL: Mutex<Option<Tunnel>> = Mutex::new(None);

/// Port préféré sur ce PC (le même que sur le serveur, plus simple à retenir).
const PREFERRED: u16 = crate::web_page::DEFAULT_PORT;

fn target_of(config: &Config, remote_port: u16) -> (String, u16, String, u16) {
    (
        config.host.clone(),
        config.port,
        config.username.clone(),
        remote_port,
    )
}

/// Ouvre (ou reprend) le tunnel vers la page web du serveur enregistré, qui
/// écoute sur son port `remote_port`. Renvoie le port local.
pub fn open(remote_port: u16) -> Result<u16, String> {
    let mut config = super::load().ok_or("Aucun serveur n'est enregistré.")?;
    let target = target_of(&config, remote_port);
    {
        let current = TUNNEL.lock().map_err(|_| "occupé")?;
        if let Some(t) = current.as_ref().filter(|t| t.target == target) {
            return Ok(t.local_port);
        }
    }
    close();
    // Première session tout de suite : une erreur (mot de passe, refus du
    // tunnel) s'affiche dans l'application au lieu d'une page blanche.
    let secrets = super::secrets(&config)?;
    let session = ssh::runtime().block_on(ssh::connect(&config, &secrets))?;
    super::remember_fingerprint(&mut config, &session.fingerprint);
    ssh::runtime().block_on(async {
        let test = session.forward(remote_port, 0).await?;
        drop(test);
        Ok::<_, String>(())
    })?;
    let listener = ssh::runtime().block_on(async {
        match TcpListener::bind(("127.0.0.1", PREFERRED)).await {
            Ok(l) => Ok(l),
            Err(_) => TcpListener::bind(("127.0.0.1", 0)).await,
        }
    });
    let listener = listener.map_err(|e| format!("Port local indisponible : {e}"))?;
    let local_port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let session = Arc::new(AsyncMutex::new(Some(Arc::new(session))));
    ssh::runtime().spawn(serve(listener, config, remote_port, session, stopped));
    eprintln!("page web du serveur : tunnel SSH ouvert sur 127.0.0.1:{local_port}");
    *TUNNEL.lock().map_err(|_| "occupé")? = Some(Tunnel {
        target,
        local_port,
        stop,
    });
    Ok(local_port)
}

/// Port local du tunnel ouvert, s'il y en a un.
pub fn local_port() -> Option<u16> {
    TUNNEL.lock().ok()?.as_ref().map(|t| t.local_port)
}

/// Ferme le tunnel (page coupée, serveur changé ou oublié).
pub fn close() {
    if let Some(t) = TUNNEL.lock().ok().and_then(|mut t| t.take()) {
        let _ = t.stop.send(true);
        eprintln!("page web du serveur : tunnel SSH fermé");
    }
}

type Shared = Arc<AsyncMutex<Option<Arc<Session>>>>;

async fn serve(
    listener: TcpListener,
    config: Config,
    remote_port: u16,
    session: Shared,
    mut stopped: tokio::sync::watch::Receiver<bool>,
) {
    loop {
        let accepted = tokio::select! {
            _ = stopped.changed() => break,
            a = listener.accept() => a,
        };
        let Ok((mut socket, from)) = accepted else {
            continue;
        };
        // Le port local n'écoute que sur 127.0.0.1 ; prudence quand même.
        if !from.ip().is_loopback() {
            continue;
        }
        let (config, session, stopped) = (config.clone(), session.clone(), stopped.clone());
        tokio::spawn(async move {
            let Some(mut stream) = channel(&config, remote_port, from.port(), &session).await
            else {
                return;
            };
            let mut stopped = stopped;
            tokio::select! {
                _ = stopped.changed() => {}
                _ = tokio::io::copy_bidirectional(&mut socket, &mut stream) => {}
            }
        });
    }
    if let Some(s) = session.lock().await.take() {
        if let Ok(s) = Arc::try_unwrap(s) {
            s.close().await;
        }
    }
}

/// Un canal dans la session SSH, rouverte une fois si elle est tombée.
async fn channel(
    config: &Config,
    remote_port: u16,
    from: u16,
    shared: &Shared,
) -> Option<russh::ChannelStream<russh::client::Msg>> {
    for attempt in 0..2 {
        let session = {
            let mut guard = shared.lock().await;
            match guard.as_ref().filter(|s| s.alive() && attempt == 0) {
                Some(s) => s.clone(),
                None => {
                    let secrets = super::secrets(config).ok()?;
                    match ssh::connect(config, &secrets).await {
                        Ok(s) => {
                            let s = Arc::new(s);
                            *guard = Some(s.clone());
                            s
                        }
                        Err(e) => {
                            eprintln!("page web du serveur : tunnel SSH impossible : {e}");
                            return None;
                        }
                    }
                }
            }
        };
        match session.forward(remote_port, from).await {
            Ok(stream) => return Some(stream),
            Err(e) if attempt == 1 => {
                eprintln!("page web du serveur : {e}");
            }
            Err(_) => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// Tunnel réel vers un serveur SSH d'essai où la page web écoute en
    /// « tunnel ». Lancé seulement à la main :
    /// VELDRA_TEST_SSH=hôte:port:utilisateur VELDRA_TEST_SSH_PASSWORD=…
    /// cargo test -- --ignored vrai_tunnel
    #[test]
    #[ignore]
    fn real_tunnel() {
        let target = std::env::var("VELDRA_TEST_SSH").expect("VELDRA_TEST_SSH");
        let mut parts = target.split(':');
        let config = Config {
            id: "c1".into(),
            name: String::new(),
            kind_choice: Default::default(),
            last_ok: None,
            kind: super::super::Kind::Ssh,
            host: parts.next().unwrap().into(),
            port: parts.next().unwrap().parse().unwrap(),
            username: parts.next().unwrap().into(),
            auth: super::super::Auth::Password,
            fingerprint: String::new(),
            installed: true,
        };
        let secrets = super::super::Secrets {
            password: std::env::var("VELDRA_TEST_SSH_PASSWORD").unwrap_or_default(),
            key: String::new(),
            passphrase: None,
        };
        let rt = ssh::runtime();
        let session = rt.block_on(ssh::connect(&config, &secrets)).unwrap();
        let listener = rt.block_on(TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        let (_stop, stopped) = tokio::sync::watch::channel(false);
        let shared = Arc::new(AsyncMutex::new(Some(Arc::new(session))));
        rt.spawn(serve(listener, config, PREFERRED, shared, stopped));
        for _ in 0..3 {
            let body = rt.block_on(async {
                let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
                s.write_all(b"GET /web/etat HTTP/1.0\r\nHost: localhost\r\n\r\n")
                    .await
                    .unwrap();
                let mut out = String::new();
                s.read_to_string(&mut out).await.unwrap();
                out
            });
            println!("{body}");
            assert!(body.contains("\"acces\":\"tunnel\""), "{body}");
        }
    }
}
