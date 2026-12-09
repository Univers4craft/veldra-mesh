//! Recherche chez les autres Veldra.
//!
//! Quand une recherche trouve peu de fiches sur ce PC, l'interface demande
//! au service de poser la question à une vingtaine de Veldra connectés.
//! Chacun répond avec au plus `MAX_RESULTS` fiches signées, prises dans ce
//! qu'il transmet déjà au relevé (jamais ses sources personnelles). Les
//! fiches reçues passent par le même contrôle que le relevé (signature,
//! quota par clé, voir `peers::admit`), entrent au catalogue avec l'origine
//! « pair », et l'interface relance sa recherche.
//!
//! Limites anti-abus :
//! - côté serveur, `PER_ADDRESS` recherches par minute et par demandeur
//!   (son adresse IP, ou son identifiant Iroh vérifié quand la demande
//!   arrive par le tunnel), et `GLOBAL` en tout ; au-delà, réponse 429 ;
//! - côté demandeur, une recherche distante à la fois, au plus une toutes
//!   les `MIN_GAP`, et la même question n'est pas reposée avant `REPEAT`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tiny_http::{Header, Request, Response};
use veldra_core::listing::{Category, Listing};
use veldra_core::settings::Settings;

use crate::catalogue::{Catalogue, Readers};
use crate::peers::PeerList;

/// Fiches au plus dans une réponse.
pub const MAX_RESULTS: u32 = 100;
/// Veldra interrogés au plus pour une recherche.
pub const MAX_PEERS: usize = 20;
/// Longueur maximale d'une question (en caractères).
const MAX_QUERY: usize = 100;
const PER_ADDRESS: usize = 10;
const GLOBAL: usize = 120;
const WINDOW: Duration = Duration::from_secs(60);
const PEER_TIMEOUT: Duration = Duration::from_secs(6);
/// Attente totale au plus, réponses des pairs comprises : au-delà, la
/// recherche rend la main même si un pair ou le catalogue traîne.
const DEADLINE: Duration = Duration::from_secs(7);
/// Attente de plus, au plus, pour faire entrer les fiches déjà reçues.
/// Le reste entre ensuite en arrière-plan (`Outcome::pending`).
const ADMIT_WAIT: Duration = Duration::from_secs(2);
const MIN_GAP: Duration = Duration::from_secs(3);
const REPEAT: Duration = Duration::from_secs(2 * 60);
/// Taille maximale d'une réponse : 100 fiches avec leur miniature.
const MAX_BYTES: usize = 8 * 1024 * 1024;

static READERS: OnceLock<Readers> = OnceLock::new();

/// Connexions de lecture réservées aux recherches des autres Veldra : elles
/// ne prennent jamais celles de l'interface.
pub fn init(readers: Readers) {
    let _ = READERS.set(readers);
}

/// Connexions de lecture des demandes des autres Veldra (voir `init`).
pub fn readers() -> Option<&'static Readers> {
    READERS.get()
}

/// Réponse d'un Veldra à une recherche.
#[derive(Serialize, Deserialize, Default)]
struct Answer {
    #[serde(rename = "fiches")]
    listings: Vec<Listing>,
    /// Tampons de preuve de travail des clés des fiches (voir `quotas`).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    #[serde(rename = "cles")]
    keys: BTreeMap<String, u64>,
}

// ---------------------------------------------------------------- serveur

/// Qui pose la question : une adresse IP (voie HTTP directe) ou un pair
/// Iroh (identifiant vérifié par le tunnel).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Caller {
    Address(IpAddr),
    Peer([u8; 32]),
}

impl Caller {
    /// Demandeur d'une requête reçue par le serveur de fiches. Toutes les
    /// requêtes arrivent de 127.0.0.1 (porte d'entrée ou tunnel Iroh) :
    /// l'origine réelle est celle notée par `quic::front`.
    fn of(request: &Request) -> Option<Self> {
        match crate::quic::front::origin(request.remote_addr())? {
            crate::quic::front::Origin::Direct(a) if !a.ip().is_loopback() => {
                Some(Self::Address(a.ip()))
            }
            crate::quic::front::Origin::Direct(_) => None,
            crate::quic::front::Origin::Iroh(id) => Some(Self::Peer(id)),
        }
    }
}

/// Fenêtres glissantes des recherches reçues.
#[derive(Default)]
struct Limiter {
    all: VecDeque<Instant>,
    by_address: HashMap<Caller, VecDeque<Instant>>,
}

impl Limiter {
    fn allow(&mut self, from: Option<Caller>, now: Instant) -> bool {
        let expired = |q: &mut VecDeque<Instant>| {
            while q.front().is_some_and(|t| now.duration_since(*t) >= WINDOW) {
                q.pop_front();
            }
        };
        expired(&mut self.all);
        self.by_address.retain(|_, q| {
            expired(q);
            !q.is_empty()
        });
        if self.all.len() >= GLOBAL {
            return false;
        }
        if let Some(ip) = from {
            let q = self.by_address.entry(ip).or_default();
            if q.len() >= PER_ADDRESS {
                return false;
            }
            q.push_back(now);
        }
        self.all.push_back(now);
        true
    }
}

fn limiter() -> &'static Mutex<Limiter> {
    static LIMITER: OnceLock<Mutex<Limiter>> = OnceLock::new();
    LIMITER.get_or_init(Default::default)
}

/// Question lue dans l'adresse `/v1/recherche?q=…&cat=…`.
fn parse(url: &str) -> Option<(String, Option<Category>)> {
    let query = url.strip_prefix("/v1/recherche?")?;
    let mut q = None;
    let mut cat = None;
    for (k, v) in url::form_urlencoded::parse(query.as_bytes()) {
        match k.as_ref() {
            "q" => q = Some(v.into_owned()),
            "cat" => cat = Category::parse(&v),
            _ => {}
        }
    }
    let q = q?.trim().to_owned();
    (q.chars().count() >= 2 && q.chars().count() <= MAX_QUERY).then_some((q, cat))
}

/// Répond aux recherches des autres Veldra ; rend la requête si elle ne
/// les concerne pas. `enabled` : l'échange avec les pairs est activé.
pub fn handle(request: Request, enabled: bool) -> Option<Request> {
    if !request.url().starts_with("/v1/recherche?") {
        return Some(request);
    }
    let json = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    let reply = |request: Request, code: u16, body: String| {
        let _ = request.respond(
            Response::from_string(body)
                .with_status_code(code)
                .with_header(json.clone()),
        );
    };
    let Some(readers) = READERS.get().filter(|_| enabled) else {
        reply(request, 404, "{}".into());
        return None;
    };
    let Some((query, category)) = parse(request.url()) else {
        reply(request, 400, "{}".into());
        return None;
    };
    let from = Caller::of(&request);
    let allowed = limiter()
        .lock()
        .map(|mut l| l.allow(from, Instant::now()))
        .unwrap_or(false);
    if !allowed {
        reply(request, 429, "{}".into());
        return None;
    }
    let answer = {
        let cat = readers.heavy();
        let listings = cat
            .search_public(&query, category, MAX_RESULTS)
            .unwrap_or_default();
        let keys = cat.key_works_for(listings.iter().map(|f| f.body.publisher.as_str()));
        Answer { listings, keys }
    };
    reply(
        request,
        200,
        serde_json::to_string(&answer).unwrap_or_default(),
    );
    None
}

// ---------------------------------------------------------------- demandeur

/// Bilan d'une recherche distante, pour l'interface.
#[derive(Serialize, Default, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// Veldra interrogés.
    pub asked: usize,
    /// Veldra qui ont répondu.
    pub answered: usize,
    /// Nouvelles fiches entrées au catalogue.
    pub added: usize,
    /// Des fiches reçues entrent encore au catalogue, en arrière-plan.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pending: bool,
    /// Pas de recherche : échange coupé, trop tôt, ou déjà posée.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skipped: Option<&'static str>,
}

#[derive(Default)]
struct Recent {
    last: Option<Instant>,
    asked: HashMap<String, Instant>,
}

fn recent() -> &'static Mutex<Recent> {
    static RECENT: OnceLock<Mutex<Recent>> = OnceLock::new();
    RECENT.get_or_init(Default::default)
}

/// Une seule recherche distante à la fois.
fn running() -> &'static Mutex<()> {
    static RUNNING: OnceLock<Mutex<()>> = OnceLock::new();
    RUNNING.get_or_init(Default::default)
}

/// Vrai si cette question peut partir maintenant (et la note comme posée).
fn may_ask(key: &str, now: Instant) -> Result<(), &'static str> {
    let mut r = recent().lock().map_err(|_| "occupe")?;
    if r.last.is_some_and(|t| now.duration_since(t) < MIN_GAP) {
        return Err("trop-tot");
    }
    r.asked.retain(|_, t| now.duration_since(*t) < REPEAT);
    if r.asked.contains_key(key) {
        return Err("deja-posee");
    }
    r.last = Some(now);
    r.asked.insert(key.to_owned(), now);
    Ok(())
}

/// Pose la question aux Veldra connectés et fait entrer les fiches reçues.
/// Rend la main en `DEADLINE` + `ADMIT_WAIT` au plus, quoi qu'il arrive.
pub fn ask(
    peers: &PeerList,
    catalogue: &Arc<Mutex<Catalogue>>,
    settings: &RwLock<Settings>,
    query: &str,
    category: Option<Category>,
) -> Outcome {
    let query = query.trim();
    if !settings.read().map(|s| s.sources.peers).unwrap_or(false) {
        return skipped("echange-coupe");
    }
    let count = query.chars().count();
    if !(2..=MAX_QUERY).contains(&count) {
        return skipped("question");
    }
    let key = format!(
        "{}\u{0}{}",
        query.to_lowercase(),
        category.map(Category::as_str).unwrap_or_default()
    );
    let Ok(_running) = running().try_lock() else {
        return skipped("occupe");
    };
    if let Err(why) = may_ask(&key, Instant::now()) {
        return skipped(why);
    }
    let mut list = crate::peers::usable(peers);
    shuffle(&mut list);
    list.truncate(MAX_PEERS);
    let addresses: Vec<String> = list.iter().map(|p| p.to_string()).collect();
    ask_addresses(&addresses, catalogue, query, category)
}

fn skipped(why: &'static str) -> Outcome {
    Outcome {
        skipped: Some(why),
        ..Default::default()
    }
}

/// Interroge `addresses`. Les réponses sont attendues sur un moteur
/// asynchrone à part, créé pour l'occasion : un moteur principal saturé
/// (Iroh, torrents) ne peut plus bloquer la recherche, ce qui la laissait
/// « occupée » pendant des minutes. Les fiches reçues entrent au catalogue
/// sur un fil à part, au fil des réponses : l'interface les voit arriver.
fn ask_addresses(
    addresses: &[String],
    catalogue: &Arc<Mutex<Catalogue>>,
    query: &str,
    category: Option<Category>,
) -> Outcome {
    let mut outcome = Outcome {
        asked: addresses.len(),
        ..Default::default()
    };
    if addresses.is_empty() {
        return outcome;
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return outcome;
    };
    let Ok(client) =
        rt.block_on(async { crate::safe_http::peer_client(PEER_TIMEOUT, Duration::from_secs(3)) })
    else {
        return outcome;
    };
    let mut path = url::form_urlencoded::Serializer::new(String::new());
    path.append_pair("q", query);
    if let Some(c) = category {
        path.append_pair("cat", c.as_str());
    }
    let path = path.finish();

    // Entrée au catalogue, sur son propre fil.
    let (answers, inbox) = std::sync::mpsc::channel::<Answer>();
    let (finished, done) = std::sync::mpsc::channel::<()>();
    let added = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    {
        let (catalogue, daily, added) = (catalogue.clone(), crate::peers::daily(), added.clone());
        let spawned = std::thread::Builder::new()
            .name("recherche-admission".into())
            .spawn(move || {
                for mut answer in inbox {
                    answer.listings.truncate(MAX_RESULTS as usize);
                    let n = crate::peers::admit(&catalogue, &daily, &answer.listings, &answer.keys)
                        .unwrap_or(0);
                    added.fetch_add(n, std::sync::atomic::Ordering::Relaxed);
                }
                let _ = finished.send(());
            });
        if spawned.is_err() {
            return outcome;
        }
    }

    outcome.answered = rt.block_on(async {
        let mut tasks = tokio::task::JoinSet::new();
        for address in addresses {
            let (client, url) = (
                client.clone(),
                format!("http://{address}/v1/recherche?{path}"),
            );
            tasks.spawn(async move {
                tokio::time::timeout(PEER_TIMEOUT, fetch(&client, &url))
                    .await
                    .ok()
                    .and_then(Result::ok)
            });
        }
        let mut answered = 0;
        let _ = tokio::time::timeout(DEADLINE, async {
            while let Some(done) = tasks.join_next().await {
                if let Ok(Some(answer)) = done {
                    answered += 1;
                    let _ = answers.send(answer);
                }
            }
        })
        .await;
        tasks.abort_all();
        answered
    });
    drop(answers);
    drop(rt);
    outcome.pending = done.recv_timeout(ADMIT_WAIT).is_err();
    outcome.added = added.load(std::sync::atomic::Ordering::Relaxed);
    outcome
}

async fn fetch(client: &reqwest::Client, url: &str) -> anyhow::Result<Answer> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= MAX_BYTES, "réponse trop lourde");
    }
    Ok(serde_json::from_slice(&raw)?)
}

/// Mélange (Fisher-Yates) : chaque recherche interroge d'autres Veldra.
fn shuffle<T>(list: &mut [T]) {
    use rand_core::RngCore;
    for i in (1..list.len()).rev() {
        let j = (rand_core::OsRng.next_u32() as usize) % (i + 1);
        list.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiny_http::Server;

    #[test]
    fn question_is_read_and_bounded() {
        assert_eq!(
            parse("/v1/recherche?q=le+grand+bleu&cat=film"),
            Some(("le grand bleu".into(), Some(Category::Film)))
        );
        assert_eq!(
            parse("/v1/recherche?q=%C3%A9t%C3%A9"),
            Some(("été".into(), None))
        );
        assert_eq!(parse("/v1/recherche?q=a"), None);
        assert_eq!(parse(&format!("/v1/recherche?q={}", "a".repeat(101))), None);
        assert_eq!(parse("/v1/recherche?cat=film"), None);
    }

    #[test]
    fn per_address_and_global_limit_holds() {
        let mut l = Limiter::default();
        let t = Instant::now();
        let a = Caller::Address("203.0.113.1".parse().unwrap());
        for _ in 0..PER_ADDRESS {
            assert!(l.allow(Some(a), t));
        }
        assert!(!l.allow(Some(a), t));
        assert!(l.allow(Some(Caller::Address("203.0.113.2".parse().unwrap())), t));
        // Chaque pair Iroh a sa propre fenêtre, même s'ils passent tous par
        // le même tunnel local.
        let p = Caller::Peer([7; 32]);
        for _ in 0..PER_ADDRESS {
            assert!(l.allow(Some(p), t));
        }
        assert!(!l.allow(Some(p), t));
        assert!(l.allow(Some(Caller::Peer([8; 32])), t));
        // Une minute plus tard, la fenêtre est libre.
        assert!(l.allow(Some(a), t + WINDOW));
        let mut g = Limiter::default();
        for _ in 0..GLOBAL {
            assert!(g.allow(None, t));
        }
        assert!(!g.allow(None, t));
    }

    #[test]
    fn same_question_is_not_asked_again_right_away() {
        let t = Instant::now() + Duration::from_secs(3600);
        assert_eq!(may_ask("essai-unique", t), Ok(()));
        assert_eq!(
            may_ask("autre-question", t + Duration::from_secs(1)),
            Err("trop-tot")
        );
        assert_eq!(may_ask("essai-unique", t + MIN_GAP), Err("deja-posee"));
        assert_eq!(may_ask("autre-question", t + MIN_GAP * 2), Ok(()));
    }

    /// Une requête passée par le tunnel Iroh est comptée pour son pair, pas
    /// pour 127.0.0.1.
    #[test]
    fn requester_is_the_iroh_peer_not_the_tunnel() {
        use tokio::io::AsyncWriteExt;
        let server = Server::http("127.0.0.1:0").unwrap();
        let internal = server.server_addr().to_ip().unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let id = [42u8; 32];
        let caller = rt.block_on(async {
            let (mut stream, _noted) = crate::quic::front::connect_internal(
                internal,
                crate::quic::front::Origin::Iroh(id),
            )
            .await
            .unwrap();
            stream
                .write_all(b"GET /v1/recherche?q=essai HTTP/1.1\r\nHost: x\r\n\r\n")
                .await
                .unwrap();
            let request = server.recv().unwrap();
            Caller::of(&request)
        });
        assert_eq!(caller, Some(Caller::Peer(id)));
    }

    /// Un Veldra sert ses fiches ; un autre les trouve par la recherche.
    #[test]
    fn a_veldra_finds_the_listings_of_another() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.sqlite3");
        let a = Catalogue::open(&path).unwrap();
        crate::testdata::seed(&a).unwrap();
        let (_, sample) = a.since(0, 1).unwrap().remove(0);
        let word = sample
            .body
            .title
            .split(|ch: char| !ch.is_alphanumeric())
            .find(|w| w.chars().count() > 3)
            .unwrap()
            .to_owned();
        init(Readers::open(&path).unwrap());

        let server = Server::http("127.0.0.1:0").unwrap();
        let addr = server.server_addr().to_string();
        std::thread::spawn(move || {
            for request in server.incoming_requests() {
                if let Some(other) = handle(request, true) {
                    let _ = other.respond(Response::empty(404));
                }
            }
        });

        let b = Arc::new(Mutex::new(Catalogue::in_memory().unwrap()));
        let outcome = ask_addresses(&[addr.clone(), "127.0.0.1:9".into()], &b, &word, None);
        assert_eq!(outcome.asked, 2);
        assert_eq!(outcome.answered, 1);
        assert!(outcome.added >= 1);
        assert!(b.lock().unwrap().contains(&sample.id()).unwrap());
        // Reposée : rien de neuf, rien en double.
        let again = ask_addresses(&[addr], &b, &word, None);
        assert_eq!(again.added, 0);
    }
}
