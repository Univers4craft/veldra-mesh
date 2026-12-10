//! Test client of the end-to-end chain (`tools/chain`).
//!
//! Runs next to a `veldrad` (same machine or container) and talks to its
//! local API like the desktop app does: same token, same signed and sealed
//! messages. It holds its own user identity (as the app does), kept in
//! `<data dir>/e2e-user.key`.
//!
//! ```text
//! veldra-e2e api <METHOD> <PATH> [JSON]   raw call, prints the answer body
//! veldra-e2e wait-ready [SECONDS]         waits for the API to answer
//! veldra-e2e user                         prints this user's public key
//! veldra-e2e presence <PSEUDO> [ROOM]     announces this user on the mesh
//! veldra-e2e chat <ROOM> <PSEUDO> <TEXT>  posts in a public room
//! veldra-e2e send <TO_KEY> <PSEUDO> <TEXT> sends a sealed private message
//! veldra-e2e inbox                        prints the opened private messages
//! veldra-e2e web-account <PSEUDO> <PASSWORD>  account of the server web page
//! veldra-e2e bench <N> <METHOD> <PATH> [JSON]  times N calls: {p50_ms, p95_ms, max_ms}
//! ```
//!
//! Exit code 0 on success, 1 on an API error (body on stderr), 2 on a
//! usage error. Only for tests: never shipped.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};
use veldra_core::messaging::{ChatMessage, DirectMessage, Presence};
use veldra_core::web_account::WebAccount;
use veldra_core::{identity, local_api, paths, Identity};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(Failure::Usage) => {
            eprintln!("usage: see the header of tools/e2e/src/main.rs");
            ExitCode::from(2)
        }
        Err(Failure::Api(e)) => {
            eprintln!("{e}");
            ExitCode::from(1)
        }
    }
}

enum Failure {
    Usage,
    Api(String),
}

impl From<String> for Failure {
    fn from(e: String) -> Self {
        Failure::Api(e)
    }
}

fn run(args: &[&str]) -> Result<String, Failure> {
    match args {
        ["api", method, path] => Ok(call(method, path, None)?.to_string()),
        ["api", method, path, body] => {
            let body: Value =
                serde_json::from_str(body).map_err(|e| format!("invalid JSON: {e}"))?;
            Ok(call(method, path, Some(&body))?.to_string())
        }
        ["wait-ready"] => wait_ready(180).map(|_| String::new()),
        ["wait-ready", secs] => {
            wait_ready(secs.parse().map_err(|_| Failure::Usage)?).map(|_| String::new())
        }
        ["user"] => Ok(user()?.public_key_hex()),
        ["presence", pseudo] => presence(pseudo, "fr"),
        ["presence", pseudo, room] => presence(pseudo, room),
        ["chat", room, pseudo, text] => {
            let me = user()?;
            let msg = ChatMessage::new(&me, pseudo, room, text, None, now())
                .map_err(|e| e.to_string())?;
            call(
                "POST",
                "/v1/messagerie/salon",
                Some(&json!({ "message": msg })),
            )?;
            Ok(msg.id)
        }
        ["send", to, pseudo, text] => {
            let me = user()?;
            let msg = DirectMessage::new(&me, pseudo, to, text, None, now())
                .map_err(|e| e.to_string())?;
            let sealed = msg.seal().map_err(|e| e.to_string())?;
            call(
                "POST",
                "/v1/messagerie/prive",
                Some(&json!({
                    "from": me.public_key_hex(),
                    "to": to,
                    "for_recipient": hex::encode(sealed.for_recipient),
                    "for_sender": hex::encode(sealed.for_sender),
                })),
            )?;
            Ok(msg.id)
        }
        ["inbox"] => inbox(),
        ["web-account", pseudo, password] => {
            // What the app sends to its server (same file as `web_page`).
            let account = WebAccount::new(pseudo, &user()?.fingerprint(), password, now());
            let path = paths::data_dir().join("compte-web.json");
            let json = serde_json::to_vec(&account).map_err(|e| e.to_string())?;
            std::fs::write(&path, json).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(String::new())
        }
        ["bench", n, method, path] => bench(n, method, path, None),
        ["bench", n, method, path, body] => bench(n, method, path, Some(body)),
        _ => Err(Failure::Usage),
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// This client's user identity (created on first use).
fn user() -> Result<Identity, String> {
    let path: PathBuf = paths::data_dir().join("e2e-user.key");
    identity::load_or_create(&path).map_err(|e| format!("user key {}: {e}", path.display()))
}

fn presence(pseudo: &str, room: &str) -> Result<String, Failure> {
    let me = user()?;
    let node = call("GET", "/v1/messagerie/noeud", None)?;
    let node = node["node"]
        .as_str()
        .ok_or_else(|| "no node key".to_string())?
        .to_owned();
    let p = Presence::new(&me, pseudo, room, &node, now());
    call(
        "POST",
        "/v1/messagerie/presence",
        Some(&json!({ "presence": p, "online": true })),
    )?;
    Ok(me.public_key_hex())
}

/// Opened private messages, as a JSON array of {from, pseudo, text}.
fn inbox() -> Result<String, Failure> {
    let me = user()?;
    let list = call(
        "GET",
        &format!("/v1/messagerie/boite/{}", me.public_key_hex()),
        None,
    )?;
    let mut out = Vec::new();
    for row in list.as_array().into_iter().flatten() {
        let opened = row["sealed"]
            .as_str()
            .and_then(|v| hex::decode(v).ok())
            .and_then(|sealed| DirectMessage::open(&me, &sealed));
        if let Some(m) = opened {
            out.push(json!({ "from": m.from, "pseudo": m.pseudo, "text": m.text }));
        }
    }
    Ok(Value::Array(out).to_string())
}

/// Times `n` identical calls, after one warm-up call.
fn bench(n: &str, method: &str, path: &str, body: Option<&str>) -> Result<String, Failure> {
    let n: usize = n.parse().map_err(|_| Failure::Usage)?;
    let body: Option<Value> = body
        .map(serde_json::from_str)
        .transpose()
        .map_err(|e| format!("invalid JSON: {e}"))?;
    call(method, path, body.as_ref())?;
    let mut times = Vec::with_capacity(n);
    for _ in 0..n.max(1) {
        let start = Instant::now();
        call(method, path, body.as_ref())?;
        times.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| times[((times.len() - 1) as f64 * q).round() as usize];
    Ok(json!({
        "p50_ms": at(0.5).round(),
        "p95_ms": at(0.95).round(),
        "max_ms": at(1.0).round(),
    })
    .to_string())
}

fn wait_ready(secs: u64) -> Result<(), Failure> {
    let end = Instant::now() + Duration::from_secs(secs);
    loop {
        match call("GET", "/v1/maj", None) {
            Ok(_) => return Ok(()),
            Err(e) if Instant::now() >= end => {
                return Err(format!("API not ready after {secs} s: {e}").into())
            }
            Err(_) => std::thread::sleep(Duration::from_secs(2)),
        }
    }
}

/// One call to the local API (plain HTTP/1.1 on 127.0.0.1).
fn call(method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
    let token =
        std::fs::read_to_string(paths::api_token_file()).map_err(|e| format!("API token: {e}"))?;
    let body = body.map(Value::to_string).unwrap_or_default();
    let mut stream =
        TcpStream::connect(("127.0.0.1", local_api::PORT)).map_err(|e| format!("connect: {e}"))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(120)))
        .map_err(|e| e.to_string())?;
    let request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        token.trim(),
        body.len()
    );
    stream
        .write_all(request.as_bytes())
        .map_err(|e| format!("send: {e}"))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("read: {e}"))?;
    let raw = String::from_utf8_lossy(&raw);
    let (head, rest) = raw.split_once("\r\n\r\n").ok_or("malformed answer")?;
    let status: u16 = head
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .ok_or("no status")?;
    let text = if head
        .to_ascii_lowercase()
        .contains("transfer-encoding: chunked")
    {
        dechunk(rest)
    } else {
        rest.to_owned()
    };
    if !(200..300).contains(&status) {
        return Err(format!("{method} {path}: HTTP {status} {text}"));
    }
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(&text).or(Ok(Value::String(text)))
}

fn dechunk(mut rest: &str) -> String {
    let mut out = String::new();
    while let Some((size, after)) = rest.split_once("\r\n") {
        let Ok(n) = usize::from_str_radix(size.trim(), 16) else {
            break;
        };
        if n == 0 || after.len() < n {
            break;
        }
        out.push_str(&after[..n]);
        rest = after[n..].trim_start_matches("\r\n");
    }
    out
}
