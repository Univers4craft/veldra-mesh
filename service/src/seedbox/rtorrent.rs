//! rTorrent par son API XML-RPC, directement (`/RPC2` derrière nginx ou
//! Apache) ou à travers ruTorrent (plugins `httprpc` et `rpc`), avec
//! l'authentification HTTP Basic de la seedbox. L'utilisateur colle l'adresse
//! de ruTorrent ou celle du point XML-RPC : le bon point d'entrée est cherché
//! une fois, puis gardé en session.

use reqwest::StatusCode;

use super::{
    bad_login, net_error, ratio, session, set_session, Answer, Ask, Details, Login, Status, Torrent,
};

/// Points d'entrée essayés sous l'adresse donnée, du plus courant au moins courant.
const ENDPOINTS: [&str; 3] = ["plugins/httprpc/action.php", "plugins/rpc/rpc.php", "RPC2"];

/// Champs demandés pour chaque torrent, dans l'ordre lu par [`torrent`].
const FIELDS: [&str; 13] = [
    "d.hash=",
    "d.name=",
    "d.size_bytes=",
    "d.completed_bytes=",
    "d.down.rate=",
    "d.up.rate=",
    "d.ratio=",
    "d.state=",
    "d.is_active=",
    "d.complete=",
    "d.hashing=",
    "d.message=",
    "d.free_diskspace=",
];

/// Valeur XML-RPC.
#[derive(Debug, Clone, PartialEq)]
enum Value {
    Int(i64),
    Double(f64),
    Str(String),
    Array(Vec<Value>),
    Struct(Vec<(String, Value)>),
    Other,
}

impl Value {
    fn int(&self) -> i64 {
        match self {
            Value::Int(i) => *i,
            Value::Double(d) => *d as i64,
            Value::Str(s) => s.trim().parse().unwrap_or(0),
            _ => 0,
        }
    }

    fn uint(&self) -> u64 {
        self.int().max(0) as u64
    }

    fn text(&self) -> String {
        match self {
            Value::Str(s) => s.clone(),
            Value::Int(i) => i.to_string(),
            _ => String::new(),
        }
    }

    fn items(&self) -> &[Value] {
        match self {
            Value::Array(a) => a,
            _ => &[],
        }
    }
}

/// Ce que renvoie une adresse interrogée.
#[derive(Debug, PartialEq)]
enum Outcome {
    Reply(Value),
    Fault(String),
    /// Pas une réponse XML-RPC (page HTML, 404…) : ce n'est pas le bon point d'entrée.
    NotRpc,
}

pub(super) async fn run(login: &Login<'_>, ask: Ask<'_>) -> Result<Answer, String> {
    match ask {
        Ask::Add(magnet) => {
            call(login, "load.start", &["", magnet]).await?;
            Ok(Answer::Added)
        }
        Ask::Details(hash) => {
            let upper = hash.to_ascii_uppercase();
            let target = [upper.as_str()];
            let name = call(login, "d.name", &target)
                .await
                .map_err(|e| {
                    if e.contains("Could not find info-hash") {
                        "Ce torrent n'est plus sur la seedbox.".to_owned()
                    } else {
                        e
                    }
                })?
                .text();
            let size = call(login, "d.size_bytes", &target).await?.uint();
            let done = call(login, "d.completed_bytes", &target).await?.uint();
            let private = call(login, "d.is_private", &target).await?.int() != 0;
            let files = call(
                login,
                "f.multicall",
                &[upper.as_str(), "", "f.path=", "f.size_bytes="],
            )
            .await?;
            let trackers = call(login, "t.multicall", &[upper.as_str(), "", "t.url="]).await?;
            Ok(Answer::Details(details(
                hash, name, size, done, private, &files, &trackers,
            )))
        }
        Ask::Status => {
            let mut params = vec!["", "main"];
            params.extend(FIELDS);
            let list = call(login, "d.multicall2", &params).await?;
            let mut global = [0u64; 4];
            for (slot, method) in global.iter_mut().zip([
                "throttle.global_down.rate",
                "throttle.global_up.rate",
                "throttle.global_down.total",
                "throttle.global_up.total",
            ]) {
                *slot = call(login, method, &[""]).await?.uint();
            }
            Ok(Answer::Status(status(&list, global)))
        }
    }
}

/// Appelle `method`, en cherchant d'abord le point d'entrée si besoin.
async fn call(login: &Login<'_>, method: &str, params: &[&str]) -> Result<Value, String> {
    let body = request(method, params);
    if let Some(known) = session() {
        if let Ok(url) = url::Url::parse(&known) {
            match post(login, &url, &body).await? {
                Outcome::Reply(v) => return Ok(v),
                Outcome::Fault(e) => return Err(format!("rTorrent : {e}")),
                Outcome::NotRpc => set_session(None),
            }
        }
    }
    for url in candidates(login.base) {
        match post(login, &url, &body).await? {
            Outcome::Reply(v) => {
                set_session(Some(url.to_string()));
                return Ok(v);
            }
            Outcome::Fault(e) => {
                set_session(Some(url.to_string()));
                return Err(format!("rTorrent : {e}"));
            }
            Outcome::NotRpc => {}
        }
    }
    Err(
        "Aucune API XML-RPC de rTorrent à cette adresse. Indiquez l'adresse de ruTorrent \
         (plugin httprpc ou rpc actif) ou celle du point /RPC2 de rTorrent."
            .into(),
    )
}

/// Adresses à essayer : celle donnée si elle vise déjà un point XML-RPC, sinon
/// les points habituels sous elle.
fn candidates(base: &url::Url) -> Vec<url::Url> {
    let path = base.path().trim_end_matches('/');
    let last = path.rsplit('/').next().unwrap_or("");
    if last.eq_ignore_ascii_case("RPC2") || last.ends_with(".php") {
        let mut exact = base.clone();
        exact.set_path(path);
        return vec![exact];
    }
    ENDPOINTS.iter().filter_map(|e| base.join(e).ok()).collect()
}

async fn post(login: &Login<'_>, url: &url::Url, body: &str) -> Result<Outcome, String> {
    let mut req = login
        .client
        .post(url.clone())
        .header(reqwest::header::CONTENT_TYPE, "text/xml")
        .body(body.to_owned());
    if !login.user.is_empty() || !login.password.is_empty() {
        req = req.basic_auth(login.user, Some(login.password));
    }
    let reply = req.send().await.map_err(net_error)?;
    match reply.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(bad_login()),
        s if s.is_success() => {
            let text = reply.text().await.map_err(net_error)?;
            Ok(parse(&text))
        }
        StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED => Ok(Outcome::NotRpc),
        s if s.is_server_error() => Err(format!(
            "La seedbox a répondu {s} : rTorrent est peut-être arrêté."
        )),
        _ => Ok(Outcome::NotRpc),
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Corps d'un `methodCall` dont tous les paramètres sont des chaînes.
fn request(method: &str, params: &[&str]) -> String {
    let mut xml = format!(
        "<?xml version=\"1.0\"?><methodCall><methodName>{}</methodName><params>",
        escape(method)
    );
    for p in params {
        xml.push_str("<param><value><string>");
        xml.push_str(&escape(p));
        xml.push_str("</string></value></param>");
    }
    xml.push_str("</params></methodCall>");
    xml
}

fn parse(xml: &str) -> Outcome {
    let Ok(doc) = roxmltree::Document::parse(xml.trim_start()) else {
        return Outcome::NotRpc;
    };
    let root = doc.root_element();
    if root.tag_name().name() != "methodResponse" {
        return Outcome::NotRpc;
    }
    if let Some(fault) = child(root, "fault") {
        let v = child(fault, "value").map(value).unwrap_or(Value::Other);
        let text = match &v {
            Value::Struct(m) => m
                .iter()
                .find(|(k, _)| k == "faultString")
                .map(|(_, v)| v.text())
                .unwrap_or_default(),
            _ => String::new(),
        };
        return Outcome::Fault(if text.is_empty() {
            "erreur inconnue".into()
        } else {
            text
        });
    }
    let v = child(root, "params")
        .and_then(|p| child(p, "param"))
        .and_then(|p| child(p, "value"))
        .map(value)
        .unwrap_or(Value::Other);
    Outcome::Reply(v)
}

fn child<'a, 'i>(n: roxmltree::Node<'a, 'i>, name: &str) -> Option<roxmltree::Node<'a, 'i>> {
    elements(n, name).next()
}

fn elements<'a, 'i, 'n>(
    n: roxmltree::Node<'a, 'i>,
    name: &'n str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + 'n
where
    'a: 'n,
    'i: 'n,
{
    n.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name)
}

/// Lit un nœud `<value>`.
fn value(node: roxmltree::Node<'_, '_>) -> Value {
    let Some(typed) = node.children().find(|c| c.is_element()) else {
        // Sans balise de type, la valeur est une chaîne.
        return Value::Str(node.text().unwrap_or("").to_owned());
    };
    let text = typed.text().unwrap_or("").trim();
    match typed.tag_name().name() {
        "i4" | "i8" | "int" => Value::Int(text.parse().unwrap_or(0)),
        "boolean" => Value::Int(i64::from(text == "1")),
        "double" => Value::Double(text.parse().unwrap_or(0.0)),
        "string" => Value::Str(typed.text().unwrap_or("").to_owned()),
        "array" => Value::Array(
            elements(typed, "data")
                .flat_map(|d| elements(d, "value"))
                .map(value)
                .collect(),
        ),
        "struct" => Value::Struct(
            elements(typed, "member")
                .filter_map(|m| {
                    let name = elements(m, "name").next()?.text().unwrap_or("").to_owned();
                    let v = elements(m, "value").next().map(value)?;
                    Some((name, v))
                })
                .collect(),
        ),
        _ => Value::Other,
    }
}

fn torrent(row: &[Value]) -> Option<(Torrent, u64)> {
    if row.len() < FIELDS.len() {
        return None;
    }
    let size = row[2].uint();
    let done = row[3].uint();
    let message = row[11].text();
    let state = if row[10].int() != 0 {
        "verification"
    } else if !message.is_empty() && !message.starts_with("Tracker:") {
        "erreur"
    } else if row[7].int() == 0 || row[8].int() == 0 {
        "pause"
    } else if row[9].int() != 0 {
        "partage"
    } else {
        "telechargement"
    };
    let t = Torrent {
        hash: row[0].text().to_ascii_lowercase(),
        name: row[1].text(),
        size,
        progress: if size > 0 {
            (done as f64 / size as f64).clamp(0.0, 1.0)
        } else {
            0.0
        },
        down_bps: row[4].uint(),
        up_bps: row[5].uint(),
        // rTorrent compte le ratio en millièmes.
        ratio: row[6].int().max(0) as f64 / 1000.0,
        published: false,
        state,
    };
    Some((t, row[12].uint()))
}

fn details(
    hash: &str,
    name: String,
    size: u64,
    done: u64,
    private: bool,
    files: &Value,
    trackers: &Value,
) -> Details {
    // Fichier unique : rTorrent donne son seul nom, sans le dossier.
    let files = files
        .items()
        .iter()
        .filter_map(|row| match row.items() {
            [path, size, ..] => Some((path.text(), size.uint())),
            _ => None,
        })
        .collect();
    Details {
        hash: hash.to_owned(),
        name,
        size,
        progress: if size > 0 {
            (done as f64 / size as f64).clamp(0.0, 1.0)
        } else {
            0.0
        },
        private: Some(private),
        trackers: trackers
            .items()
            .iter()
            .filter_map(|row| row.items().first().map(Value::text))
            // rTorrent ajoute ses pseudo-trackers « dht:// ».
            .filter(|u| !u.starts_with("dht://"))
            .collect(),
        files,
    }
}

/// `global` : débits de réception et d'envoi, puis totaux reçus et envoyés
/// depuis le démarrage de rTorrent.
fn status(list: &Value, global: [u64; 4]) -> Status {
    let mut free = None;
    let mut torrents: Vec<Torrent> = list
        .items()
        .iter()
        .filter_map(|row| torrent(row.items()))
        .map(|(t, disk)| {
            // rTorrent ne donne la place libre que par torrent (celle de son disque).
            if disk > 0 {
                free = Some(free.map_or(disk, |f: u64| f.max(disk)));
            }
            t
        })
        .collect();
    torrents.sort_by_key(|a| a.name.to_lowercase());
    let [down_bps, up_bps, downloaded, uploaded] = global;
    Status {
        down_bps,
        up_bps,
        free_bytes: free,
        uploaded,
        downloaded,
        ratio: ratio(uploaded, downloaded),
        torrents,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Réponse relevée contre rTorrent 0.16.28 (ruTorrent, plugin httprpc, Docker).
    const MULTICALL: &str = r#"<?xml version="1.0"?><methodResponse><params><param><value><array><data><value><array><data><value><string>DD8255ECDC7CA55FB0BBF81323D87062DB1F6D1C</string></value><value><string>Big Buck Bunny</string></value><value><i8>276445467</i8></value><value><i8>96206848</i8></value><value><i8>32524839</i8></value><value><i8>0</i8></value><value><i8>0</i8></value><value><i8>1</i8></value><value><i8>1</i8></value><value><i8>0</i8></value><value><i8>0</i8></value><value><string></string></value><value><i8>88663457792</i8></value></data></array></value></data></array></value></param></params></methodResponse>"#;

    /// Contre une vraie seedbox (rTorrent direct ou ruTorrent) :
    /// `RT_URL=http://127.0.0.1:8080/ RT_USER=… RT_PASS=… cargo test -p veldrad live_rtorrent -- --ignored --nocapture`
    /// Avec `RT_MAGNET=magnet:?…`, le magnet est aussi envoyé.
    #[test]
    #[ignore]
    fn live_rtorrent() {
        let env = |k: &str| std::env::var(k).unwrap_or_default();
        let base = url::Url::parse(&super::super::clean_url(&env("RT_URL")).unwrap()).unwrap();
        let client = super::super::client().unwrap();
        let (user, password) = (env("RT_USER"), env("RT_PASS"));
        let login = Login {
            client: &client,
            base: &base,
            user: &user,
            password: &password,
        };
        let rt = tokio::runtime::Runtime::new().unwrap();
        set_session(None);
        let magnet = env("RT_MAGNET");
        if !magnet.is_empty() {
            assert!(matches!(
                rt.block_on(run(&login, Ask::Add(&magnet))),
                Ok(Answer::Added)
            ));
            println!("magnet envoyé par {:?}", session());
        }
        match rt.block_on(run(&login, Ask::Status)) {
            Ok(Answer::Status(st)) => {
                println!("OK par {:?}, {} torrents", session(), st.torrents.len());
                for t in &st.torrents {
                    println!("  {t:?}");
                }
                println!(
                    "  ↓ {} ↑ {} libre {:?} ratio {:?}",
                    st.down_bps, st.up_bps, st.free_bytes, st.ratio
                );
            }
            Ok(_) => unreachable!(),
            Err(e) => panic!("{e}"),
        }
        let wrong = Login {
            password: "mauvais",
            ..login
        };
        set_session(None);
        let refused = rt.block_on(run(&wrong, Ask::Status));
        assert_eq!(refused.err(), Some(bad_login()));
    }

    #[test]
    fn details_are_read() {
        let row = |a: &str, b: i64| Value::Array(vec![Value::Str(a.into()), Value::Int(b)]);
        let files = Value::Array(vec![row("film.mkv", 90), row("film.nfo", 10)]);
        let trackers = Value::Array(vec![
            Value::Array(vec![Value::Str("dht://".into())]),
            Value::Array(vec![Value::Str("udp://t.example:80/announce".into())]),
        ]);
        let d = details("ab", "Film".into(), 100, 100, false, &files, &trackers);
        assert_eq!(d.progress, 1.0);
        assert_eq!(d.files.len(), 2);
        assert_eq!(d.trackers, ["udp://t.example:80/announce"]);
        assert_eq!(d.private, Some(false));
    }

    #[test]
    fn requests_are_escaped() {
        let xml = request("load.start", &["", "magnet:?xt=urn:btih:ab&dn=A<B>"]);
        assert!(xml.contains("<methodName>load.start</methodName>"));
        assert!(xml.contains("magnet:?xt=urn:btih:ab&amp;dn=A&lt;B&gt;"));
        assert!(roxmltree::Document::parse(&xml).is_ok());
    }

    #[test]
    fn multicall_is_read() {
        let Outcome::Reply(list) = parse(MULTICALL) else {
            panic!("réponse non lue");
        };
        let st = status(&list, [100, 20, 4000, 2000]);
        let t = &st.torrents[0];
        assert_eq!(t.hash, "dd8255ecdc7ca55fb0bbf81323d87062db1f6d1c");
        assert_eq!(t.name, "Big Buck Bunny");
        assert_eq!(t.state, "telechargement");
        assert!((t.progress - 0.348).abs() < 0.001);
        assert_eq!(t.down_bps, 32524839);
        assert_eq!(st.free_bytes, Some(88663457792));
        assert_eq!(st.ratio, Some(0.5));
        assert_eq!(st.down_bps, 100);
    }

    #[test]
    fn states_are_mapped() {
        let row = |state: i64, active: i64, complete: i64, hashing: i64, msg: &str| {
            let mut r = vec![Value::Int(0); FIELDS.len()];
            r[0] = Value::Str("AB".into());
            r[2] = Value::Int(10);
            r[6] = Value::Int(2500);
            r[7] = Value::Int(state);
            r[8] = Value::Int(active);
            r[9] = Value::Int(complete);
            r[10] = Value::Int(hashing);
            r[11] = Value::Str(msg.into());
            torrent(&r).unwrap().0
        };
        assert_eq!(row(1, 1, 1, 0, "").state, "partage");
        assert_eq!(row(1, 1, 1, 0, "").ratio, 2.5);
        assert_eq!(row(0, 0, 1, 0, "").state, "pause");
        assert_eq!(row(1, 0, 0, 0, "").state, "pause");
        assert_eq!(row(1, 1, 0, 1, "").state, "verification");
        assert_eq!(
            row(1, 1, 0, 0, "Tracker: [Timeout was reached]").state,
            "telechargement"
        );
        assert_eq!(
            row(0, 0, 0, 0, "Storage error: [No space left]").state,
            "erreur"
        );
    }

    #[test]
    fn faults_and_pages_are_told_apart() {
        let fault = r#"<?xml version="1.0"?><methodResponse><fault><value><struct><member><name>faultCode</name><value><i8>-506</i8></value></member><member><name>faultString</name><value><string>method 'nope.x' not defined</string></value></member></struct></value></fault></methodResponse>"#;
        assert_eq!(
            parse(fault),
            Outcome::Fault("method 'nope.x' not defined".into())
        );
        assert_eq!(
            parse("<!DOCTYPE html><html><body>ruTorrent</body></html>"),
            Outcome::NotRpc
        );
        assert_eq!(parse("{\"ok\":true}"), Outcome::NotRpc);
        assert_eq!(
            parse("<methodResponse><params><param><value>0.9.8</value></param></params></methodResponse>"),
            Outcome::Reply(Value::Str("0.9.8".into()))
        );
    }

    #[test]
    fn endpoints_are_guessed() {
        let list = |u: &str| -> Vec<String> {
            candidates(&url::Url::parse(u).unwrap())
                .into_iter()
                .map(|u| u.to_string())
                .collect()
        };
        assert_eq!(
            list("https://box.example/rutorrent/"),
            [
                "https://box.example/rutorrent/plugins/httprpc/action.php",
                "https://box.example/rutorrent/plugins/rpc/rpc.php",
                "https://box.example/rutorrent/RPC2",
            ]
        );
        assert_eq!(
            list("https://box.example:8000/RPC2/"),
            ["https://box.example:8000/RPC2"]
        );
        assert_eq!(
            list("https://box.example/rutorrent/plugins/rpc/rpc.php/"),
            ["https://box.example/rutorrent/plugins/rpc/rpc.php"]
        );
    }
}
