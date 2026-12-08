//! Lettres au créateur (voir `veldra_core::creator_mail`) : ce PC les garde
//! toutes et les repasse aux autres Veldra, sans pouvoir les lire.
//!
//! Toutes les trois minutes, il demande à chaque pair la liste de ses
//! lettres et va chercher celles qui lui manquent. Le PC du créateur fait
//! exactement la même chose : rien ne le distingue des autres.
//!
//! Garder le courrier des autres ne doit pas remplir le disque : chaque
//! lettre note sa provenance (le pair qui l'a donnée, par bloc /24, ou
//! « ici »). Une provenance ne peut occuper qu'un quart de la place ; au-delà
//! des plafonds, ce sont les lettres de la provenance la plus chargée qui
//! partent d'abord, les plus anciennes en premier. Celui qui inonde ne
//! chasse donc que ses propres lettres.

use std::net::SocketAddrV4;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use tiny_http::{Header, Request, Response};
use veldra_core::creator_mail::{is_letter_id, Letter, TTL};

use crate::import::text::now;
use crate::peers::PeerList;

const FIRST_PASS_AFTER: Duration = Duration::from_secs(45);
const PASS_EVERY: Duration = Duration::from_secs(180);
/// Lettres gardées au plus, et poids total.
const MAX_LETTERS: i64 = 500;
const MAX_BYTES: i64 = 96 * 1024 * 1024;
/// Part d'une même provenance : un quart du nombre et du poids.
const MAX_LETTERS_PER_SOURCE: i64 = MAX_LETTERS / 4;
const MAX_BYTES_PER_SOURCE: i64 = MAX_BYTES / 4;
/// Provenance d'une lettre écrite sur ce PC.
pub const HERE: &str = "ici";
/// Lettres demandées à un même pair par passage.
const FETCH_PER_PEER: usize = 10;

pub struct CreatorMail {
    db: Mutex<Connection>,
}

#[derive(Serialize, Deserialize)]
struct Ids {
    ids: Vec<String>,
}

impl CreatorMail {
    pub fn open(path: &Path) -> rusqlite::Result<Arc<Self>> {
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> Arc<Self> {
        Self::init(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn init(db: Connection) -> rusqlite::Result<Arc<Self>> {
        db.execute_batch(
            "PRAGMA journal_mode = WAL;
             CREATE TABLE IF NOT EXISTS letters (
                 id TEXT PRIMARY KEY,
                 at INTEGER NOT NULL,
                 json TEXT NOT NULL
             );",
        )?;
        let has_source = db
            .prepare("SELECT 1 FROM pragma_table_info('letters') WHERE name = 'via'")?
            .exists([])?;
        if !has_source {
            db.execute_batch("ALTER TABLE letters ADD COLUMN via TEXT NOT NULL DEFAULT '';")?;
        }
        db.execute_batch("CREATE INDEX IF NOT EXISTS letters_via ON letters (via, at);")?;
        // Lettres d'une ancienne version (preuve de travail plus faible) ou
        // abîmées : elles ne sont plus valables.
        let now = now();
        let invalid: Vec<String> = {
            let mut stmt = db.prepare("SELECT id, json FROM letters")?;
            let rows =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
            rows.filter_map(Result::ok)
                .filter(|(id, json)| {
                    !serde_json::from_str::<Letter>(json)
                        .is_ok_and(|l| l.is_valid(now) && &l.id() == id)
                })
                .map(|(id, _)| id)
                .collect()
        };
        for id in invalid {
            db.execute("DELETE FROM letters WHERE id = ?1", [id])?;
        }
        Ok(Arc::new(Self { db: Mutex::new(db) }))
    }

    /// Garde une lettre valide pas encore connue, venue de `source` (bloc
    /// /24 du pair, ou `HERE`). Vrai si elle est nouvelle et gardée.
    pub fn add(&self, letter: &Letter, source: &str) -> bool {
        let now = now();
        if !letter.is_valid(now) {
            return false;
        }
        let Ok(json) = serde_json::to_string(letter) else {
            return false;
        };
        self.store(&letter.id(), letter.at, &json, source, now)
    }

    /// Range une lettre déjà vérifiée, dans la limite de sa provenance.
    fn store(&self, id: &str, at: u64, json: &str, source: &str, now: u64) -> bool {
        let Ok(db) = self.db.lock() else {
            return false;
        };
        // Provenance déjà à sa part : la lettre viendra peut-être d'ailleurs.
        let (count, bytes): (i64, i64) = db
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(length(json)), 0) FROM letters WHERE via = ?1",
                [source],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .unwrap_or((i64::MAX, i64::MAX));
        if count >= MAX_LETTERS_PER_SOURCE || bytes + json.len() as i64 > MAX_BYTES_PER_SOURCE {
            return false;
        }
        let added = db
            .execute(
                "INSERT OR IGNORE INTO letters (id, at, json, via) VALUES (?1, ?2, ?3, ?4)",
                params![id, at as i64, json, source],
            )
            .is_ok_and(|n| n == 1);
        if added {
            let _ = prune(&db, now);
        }
        added
            && db
                .query_row("SELECT 1 FROM letters WHERE id = ?1", [id], |_| Ok(()))
                .is_ok()
    }

    pub fn ids(&self) -> Vec<String> {
        let Ok(db) = self.db.lock() else {
            return Vec::new();
        };
        let _ = prune(&db, now());
        let Ok(mut stmt) = db.prepare("SELECT id FROM letters ORDER BY at DESC") else {
            return Vec::new();
        };
        stmt.query_map([], |r| r.get(0))
            .map(|rows| rows.filter_map(Result::ok).collect())
            .unwrap_or_default()
    }

    pub fn get(&self, id: &str) -> Option<Letter> {
        let db = self.db.lock().ok()?;
        let json: String = db
            .query_row("SELECT json FROM letters WHERE id = ?1", [id], |r| r.get(0))
            .optional()
            .ok()??;
        serde_json::from_str(&json).ok()
    }

    /// Toutes les lettres, des plus récentes aux plus anciennes.
    pub fn all(&self) -> Vec<Letter> {
        self.ids().iter().filter_map(|id| self.get(id)).collect()
    }
}

/// Retire les lettres trop vieilles ; puis, tant que les plafonds sont
/// dépassés, la plus ancienne lettre de la provenance la plus chargée.
fn prune(db: &Connection, now: u64) -> rusqlite::Result<()> {
    db.execute(
        "DELETE FROM letters WHERE at < ?1",
        [now.saturating_sub(TTL) as i64],
    )?;
    loop {
        let (count, bytes): (i64, i64) = db.query_row(
            "SELECT COUNT(*), COALESCE(SUM(length(json)), 0) FROM letters",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        if count <= MAX_LETTERS && bytes <= MAX_BYTES {
            return Ok(());
        }
        let removed = db.execute(
            "DELETE FROM letters WHERE id = (
                 SELECT id FROM letters WHERE via = (
                     SELECT via FROM letters GROUP BY via
                     ORDER BY SUM(length(json)) DESC, COUNT(*) DESC LIMIT 1)
                 ORDER BY at, id LIMIT 1)",
            [],
        )?;
        if removed == 0 {
            return Ok(());
        }
    }
}

#[cfg(test)]
use crate::messaging::quota::source_of;

/// Routes publiques `/v1/createur…` ; rend la requête si elle n'en est pas une.
pub fn handle(mail: &CreatorMail, request: Request) -> Option<Request> {
    let url = request.url().to_owned();
    let body = if url == "/v1/createur" {
        serde_json::to_string(&Ids { ids: mail.ids() }).ok()
    } else if let Some(id) = url.strip_prefix("/v1/createur/lettre?id=") {
        is_letter_id(id)
            .then(|| mail.get(id))
            .flatten()
            .and_then(|l| serde_json::to_string(&l).ok())
    } else {
        return Some(request);
    };
    let json = Header::from_bytes("Content-Type", "application/json").expect("en-tête valide");
    let response = match body {
        Some(b) => Response::from_string(b).with_header(json),
        None => Response::from_string("{}")
            .with_status_code(404)
            .with_header(json),
    };
    let _ = request.respond(response);
    None
}

pub fn start(rt: &tokio::runtime::Handle, mail: Arc<CreatorMail>, peers: PeerList) {
    let Ok(client) = crate::safe_http::peer_client(Duration::from_secs(30), Duration::from_secs(4))
    else {
        return;
    };
    rt.spawn(async move {
        tokio::time::sleep(FIRST_PASS_AFTER).await;
        loop {
            let list: Vec<SocketAddrV4> = peers.read().map(|p| p.clone()).unwrap_or_default();
            for peer in list.into_iter().take(50) {
                let _ = pull(&mail, &client, peer).await;
            }
            crate::veille::pause(PASS_EVERY).await;
        }
    });
}

/// Va chercher chez un pair les lettres que ce PC n'a pas encore.
async fn pull(
    mail: &CreatorMail,
    client: &reqwest::Client,
    peer: SocketAddrV4,
) -> anyhow::Result<()> {
    let theirs: Ids = get(client, &format!("http://{peer}/v1/createur"), 64 * 1024).await?;
    let mine: std::collections::HashSet<String> = mail.ids().into_iter().collect();
    let missing = theirs
        .ids
        .into_iter()
        .filter(|id| is_letter_id(id) && !mine.contains(id))
        .take(FETCH_PER_PEER);
    for id in missing {
        let url = format!("http://{peer}/v1/createur/lettre?id={id}");
        if let Ok(letter) = get::<Letter>(client, &url, 4 * 1024 * 1024).await {
            if letter.id() == id {
                mail.add(&letter, &crate::quic::provenance_of_peer(peer));
            }
        }
    }
    Ok(())
}

async fn get<T: serde::de::DeserializeOwned>(
    client: &reqwest::Client,
    url: &str,
    max: usize,
) -> anyhow::Result<T> {
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let mut raw = Vec::new();
    while let Some(chunk) = resp.chunk().await? {
        raw.extend_from_slice(&chunk);
        anyhow::ensure!(raw.len() <= max, "réponse trop lourde");
    }
    Ok(serde_json::from_slice(&raw)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lettre_invalide_refusee() {
        let mail = CreatorMail::in_memory();
        let letter = Letter {
            sealed: "00".repeat(100),
            at: now(),
            nonce: 0,
        };
        // Sans preuve de travail (presque sûrement), elle est refusée.
        if !letter.is_valid(now()) {
            assert!(!mail.add(&letter, HERE));
            assert!(mail.ids().is_empty());
        }
    }

    /// La preuve de travail est vérifiée par `add` ; ici, seule la place
    /// gardée par provenance compte.
    #[test]
    fn une_provenance_ne_prend_qu_un_quart() {
        let mail = CreatorMail::in_memory();
        let now = now();
        let put = |n: u64, via: &str| mail.store(&format!("{n:032x}"), now, "{}", via, now);
        let flood = source_of(std::net::Ipv4Addr::new(203, 0, 113, 7));
        let mut kept = 0;
        for n in 0..(MAX_LETTERS_PER_SOURCE as u64 + 20) {
            kept += i64::from(put(n, &flood));
        }
        assert_eq!(kept, MAX_LETTERS_PER_SOURCE);
        // Une voisine du même bloc /24 compte pour la même provenance.
        let neighbour = source_of(std::net::Ipv4Addr::new(203, 0, 113, 8));
        assert!(!put(10_000, &neighbour));
        // Une autre provenance passe toujours.
        assert!(put(10_001, HERE));
    }

    #[test]
    fn au_plafond_la_provenance_la_plus_chargee_part_d_abord() {
        let db = Connection::open_in_memory().unwrap();
        let mail = CreatorMail::init(db).unwrap();
        let conn = mail.db.lock().unwrap();
        let at = now() as i64;
        // Remplit sans passer par `add` : quatre provenances, l'une plus chargée.
        for n in 0..MAX_LETTERS + 10 {
            let via = if n < 200 {
                "gros"
            } else {
                ["a", "b", "c"][(n % 3) as usize]
            };
            conn.execute(
                "INSERT INTO letters (id, at, json, via) VALUES (?1, ?2, '{}', ?3)",
                params![format!("{n:032x}"), at + n, via],
            )
            .unwrap();
        }
        prune(&conn, now()).unwrap();
        let count = |via: &str| -> i64 {
            conn.query_row("SELECT COUNT(*) FROM letters WHERE via = ?1", [via], |r| {
                r.get(0)
            })
            .unwrap()
        };
        assert_eq!(count("gros"), 190);
        assert_eq!(count("a") + count("b") + count("c"), MAX_LETTERS - 190);
        // Les plus anciennes du gros sont parties.
        let oldest: i64 = conn
            .query_row("SELECT MIN(at) FROM letters WHERE via = 'gros'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(oldest, at + 10);
    }
}
