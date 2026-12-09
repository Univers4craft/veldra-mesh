//! Porte d'entrée du port de fiches (TCP 47812).
//!
//! Le même port sert deux choses :
//! - le serveur HTTP de fiches, gardé pour les anciennes versions de Veldra
//!   Mesh qui ne parlent pas encore Iroh ;
//! - le relais Iroh, quand ce PC est joignable depuis Internet (chemins
//!   `/relay`, `/ping`… du relais).
//!
//! La porte lit le début de chaque connexion et l'aiguille. Le serveur HTTP
//! n'écoute plus que sur 127.0.0.1 : pour qu'il sache qui l'appelle, chaque
//! connexion qu'on lui passe est notée ici (port local → origine réelle).
//! Les requêtes venues par Iroh (voir `tunnel`) sont notées de la même façon,
//! avec l'identifiant Iroh, vérifié par la poignée de main QUIC.
//!
//! Chaque connexion relayée est coupée après un long silence dans les deux
//! sens : un pair qui cesse de lire ne bloque plus un fil du serveur HTTP.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Silence (dans les deux sens) au bout duquel une connexion est coupée.
pub const IDLE: Duration = Duration::from_secs(120);
/// Délai pour recevoir le début de la requête.
const FIRST_BYTES: Duration = Duration::from_secs(15);
/// Connexions ouvertes en même temps par la porte, au plus.
const MAX_OPEN: usize = 2048;
/// Connexions au serveur HTTP de fiches ouvertes en même temps par une même
/// adresse. Le serveur n'a que quelques fils : sans limite, une seule
/// machine qui ouvre des connexions sans jamais lire les bloquerait tous.
const MAX_HTTP_PER_IP: usize = 4;

fn per_ip() -> &'static Mutex<HashMap<std::net::IpAddr, usize>> {
    static MAP: OnceLock<Mutex<HashMap<std::net::IpAddr, usize>>> = OnceLock::new();
    MAP.get_or_init(Mutex::default)
}

/// Place réservée pour une adresse ; rendue quand le garde est lâché.
struct IpSlot(std::net::IpAddr);

impl IpSlot {
    fn take(ip: std::net::IpAddr) -> Option<Self> {
        let mut map = per_ip().lock().ok()?;
        let n = map.entry(ip).or_default();
        if *n >= MAX_HTTP_PER_IP {
            return None;
        }
        *n += 1;
        Some(Self(ip))
    }
}

impl Drop for IpSlot {
    fn drop(&mut self) {
        if let Ok(mut map) = per_ip().lock() {
            if let Some(n) = map.get_mut(&self.0) {
                *n = n.saturating_sub(1);
                if *n == 0 {
                    map.remove(&self.0);
                }
            }
        }
    }
}

/// D'où vient une connexion passée au serveur HTTP local.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Directement d'Internet ou du réseau local (ancienne voie HTTP).
    Direct(SocketAddr),
    /// Par Iroh, depuis ce pair (identifiant vérifié).
    Iroh([u8; 32]),
}

fn origins() -> &'static Mutex<HashMap<u16, Origin>> {
    static MAP: OnceLock<Mutex<HashMap<u16, Origin>>> = OnceLock::new();
    MAP.get_or_init(Mutex::default)
}

static OPEN: AtomicU64 = AtomicU64::new(0);

/// Origine réelle d'une requête reçue par le serveur HTTP local.
pub fn origin(remote: Option<&SocketAddr>) -> Option<Origin> {
    let remote = remote?;
    if !remote.ip().is_loopback() {
        // Ne devrait plus arriver : le serveur n'écoute que sur 127.0.0.1.
        return Some(Origin::Direct(*remote));
    }
    origins().lock().ok()?.get(&remote.port()).copied()
}

/// Ouvre une connexion vers le serveur HTTP local en notant son origine.
/// L'origine est oubliée quand le garde est lâché.
pub async fn connect_internal(
    internal: SocketAddr,
    from: Origin,
) -> std::io::Result<(TcpStream, Noted)> {
    let stream = TcpStream::connect(internal).await?;
    let port = stream.local_addr()?.port();
    if let Ok(mut map) = origins().lock() {
        map.insert(port, from);
    }
    let _ = stream.set_nodelay(true);
    Ok((stream, Noted(port)))
}

/// Garde qui retire une origine notée.
pub struct Noted(u16);

impl Drop for Noted {
    fn drop(&mut self) {
        if let Ok(mut map) = origins().lock() {
            map.remove(&self.0);
        }
    }
}

/// Adresse du relais local, s'il tourne (lue à chaque connexion).
pub type RelayTarget = Arc<dyn Fn() -> Option<SocketAddr> + Send + Sync>;

/// Écoute le port public et aiguille chaque connexion.
pub fn start(
    rt: &tokio::runtime::Handle,
    port: u16,
    internal: SocketAddr,
    relay: RelayTarget,
) -> std::io::Result<()> {
    let std_listener = std::net::TcpListener::bind((Ipv4Addr::UNSPECIFIED, port))?;
    std_listener.set_nonblocking(true)?;
    let _guard = rt.enter();
    let listener = TcpListener::from_std(std_listener)?;
    rt.spawn(async move {
        loop {
            let Ok((stream, from)) = listener.accept().await else {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            };
            if OPEN.load(Ordering::Relaxed) as usize >= MAX_OPEN {
                continue;
            }
            let relay = relay.clone();
            tokio::spawn(async move {
                OPEN.fetch_add(1, Ordering::Relaxed);
                let _ = route(stream, from, internal, relay).await;
                OPEN.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    Ok(())
}

async fn route(
    stream: TcpStream,
    from: SocketAddr,
    internal: SocketAddr,
    relay: RelayTarget,
) -> std::io::Result<()> {
    let _ = stream.set_nodelay(true);
    let head = tokio::time::timeout(FIRST_BYTES, peek_head(&stream))
        .await
        .map_err(|_| std::io::Error::other("délai dépassé"))??;
    if is_relay_request(&head) {
        if let Some(target) = relay() {
            let up = TcpStream::connect(target).await?;
            let _ = up.set_nodelay(true);
            let (a, b) = stream.into_split();
            let (c, d) = up.into_split();
            pipe(a, b, c, d, IDLE).await;
            return Ok(());
        }
    }
    let Some(_slot) = IpSlot::take(from.ip()) else {
        return Err(std::io::Error::other(
            "trop de connexions depuis cette adresse",
        ));
    };
    let (up, _noted) = connect_internal(internal, Origin::Direct(from)).await?;
    let (a, b) = stream.into_split();
    let (c, d) = up.into_split();
    pipe(a, b, c, d, IDLE).await;
    Ok(())
}

/// Lit (sans les consommer) les premiers octets de la requête.
async fn peek_head(stream: &TcpStream) -> std::io::Result<Vec<u8>> {
    let mut buf = [0u8; 32];
    loop {
        let n = stream.peek(&mut buf).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        // Assez pour reconnaître la méthode et le chemin, ou la ligne entière.
        if n >= 24 || buf[..n].contains(&b'\n') {
            return Ok(buf[..n].to_vec());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[cfg(test)]
#[test]
fn address_does_not_take_all_threads() {
    let ip: std::net::IpAddr = "203.0.113.9".parse().unwrap();
    let slots: Vec<_> = (0..MAX_HTTP_PER_IP)
        .map(|_| IpSlot::take(ip).unwrap())
        .collect();
    assert!(IpSlot::take(ip).is_none());
    assert!(IpSlot::take("203.0.113.10".parse().unwrap()).is_some());
    drop(slots);
    assert!(IpSlot::take(ip).is_some());
}

/// Chemins servis par le relais Iroh (voir iroh-relay).
pub fn is_relay_request(head: &[u8]) -> bool {
    let line = head
        .split(|b| *b == b'\r' || *b == b'\n')
        .next()
        .unwrap_or(head);
    let mut parts = line.split(|b| *b == b' ');
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default();
    let path = path.split(|b| *b == b'?').next().unwrap_or(path);
    matches!(method, b"GET" | b"HEAD")
        && matches!(path, b"/relay" | b"/derp" | b"/ping" | b"/generate_204")
}

/// Copie dans les deux sens jusqu'à la fin, une erreur ou un long silence.
pub async fn pipe<R1, W1, R2, W2>(
    mut a_read: R1,
    mut a_write: W1,
    mut b_read: R2,
    mut b_write: W2,
    idle: Duration,
) where
    R1: AsyncRead + Unpin,
    W1: AsyncWrite + Unpin,
    R2: AsyncRead + Unpin,
    W2: AsyncWrite + Unpin,
{
    let started = Instant::now();
    let last = AtomicU64::new(0);
    let touch = || last.store(started.elapsed().as_secs(), Ordering::Relaxed);
    let up = async {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match a_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if b_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    touch();
                }
            }
        }
        let _ = b_write.shutdown().await;
    };
    let down = async {
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            match b_read.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if a_write.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    touch();
                }
            }
        }
        let _ = a_write.shutdown().await;
    };
    let watchdog = async {
        loop {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let quiet = started.elapsed().as_secs() - last.load(Ordering::Relaxed);
            if quiet >= idle.as_secs() {
                break;
            }
        }
    };
    let both = async {
        tokio::join!(up, down);
    };
    tokio::select! {
        _ = both => {}
        _ = watchdog => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_relay_paths() {
        assert!(is_relay_request(b"GET /relay HTTP/1.1\r\n"));
        assert!(is_relay_request(b"GET /ping HTTP/1.1\r\n"));
        assert!(is_relay_request(b"GET /relay?x=1 HTTP/1.1"));
        assert!(!is_relay_request(b"GET /v1/fiches?apres=0 HTTP/1.1"));
        assert!(!is_relay_request(b"POST /relay HTTP/1.1"));
        assert!(!is_relay_request(b"GET /relayx HTTP/1.1"));
    }

    #[tokio::test]
    async fn gate_notes_the_origin_then_forgets_it() {
        let internal = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = internal.local_addr().unwrap();
        let from = Origin::Iroh([7; 32]);
        let (stream, noted) = connect_internal(addr, from).await.unwrap();
        let (_, seen) = internal.accept().await.unwrap();
        assert_eq!(origin(Some(&seen)), Some(from));
        drop(noted);
        drop(stream);
        assert_eq!(origin(Some(&seen)), None);
    }

    #[tokio::test]
    async fn gate_routes_http_and_relay() {
        // Faux serveur HTTP et faux relais : chacun répond son nom.
        async fn named(name: &'static str) -> SocketAddr {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = l.local_addr().unwrap();
            tokio::spawn(async move {
                while let Ok((mut s, _)) = l.accept().await {
                    let mut buf = [0u8; 256];
                    let _ = s.read(&mut buf).await;
                    let _ = s.write_all(name.as_bytes()).await;
                }
            });
            addr
        }
        let http = named("http").await;
        let relay = named("relais").await;
        let std = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = std.local_addr().unwrap().port();
        drop(std);
        let target: RelayTarget = Arc::new(move || Some(relay));
        start(&tokio::runtime::Handle::current(), port, http, target).unwrap();
        async fn ask(port: u16, line: &str) -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
            s.write_all(line.as_bytes()).await.unwrap();
            let mut out = String::new();
            s.read_to_string(&mut out).await.unwrap();
            out
        }
        assert_eq!(
            ask(port, "GET /v1/fiches?apres=0 HTTP/1.1\r\n\r\n").await,
            "http"
        );
        assert_eq!(ask(port, "GET /relay HTTP/1.1\r\n\r\n").await, "relais");
    }
}
