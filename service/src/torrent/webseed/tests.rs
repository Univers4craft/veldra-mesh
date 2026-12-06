use std::collections::BTreeMap;
use std::sync::atomic::AtomicUsize;
use std::thread;

use super::*;
use crate::torrent::supervisor::{tick, Limits};

const PIECE: usize = 16 * 1024;

/// Contenu varié : chaque morceau a sa propre empreinte.
fn data(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i * 31 % 251) as u8 ^ seed ^ (i >> 12) as u8)
        .collect()
}

fn b(s: &str) -> Value {
    Value::Bytes(s.as_bytes().to_vec())
}

/// .torrent à plusieurs fichiers, avec ses sources web.
fn torrent(name: &str, files: &[(&str, &[u8])], seeds: Value) -> Vec<u8> {
    let all: Vec<u8> = files.iter().flat_map(|(_, d)| d.iter().copied()).collect();
    let pieces: Vec<u8> = all.chunks(PIECE).flat_map(sha1).collect();
    let list = files
        .iter()
        .map(|(path, d)| {
            let mut f = BTreeMap::new();
            f.insert(b"length".to_vec(), Value::Int(d.len() as i64));
            f.insert(
                b"path".to_vec(),
                Value::List(path.split('/').map(b).collect()),
            );
            Value::Dict(f)
        })
        .collect();
    let mut info = BTreeMap::new();
    info.insert(b"name".to_vec(), b(name));
    info.insert(b"piece length".to_vec(), Value::Int(PIECE as i64));
    info.insert(b"pieces".to_vec(), Value::Bytes(pieces));
    info.insert(b"files".to_vec(), Value::List(list));
    let mut root = BTreeMap::new();
    root.insert(b"info".to_vec(), Value::Dict(info));
    root.insert(b"url-list".to_vec(), seeds);
    bencode::encode(&Value::Dict(root))
}

/// Petit serveur web qui sert `files` (chemin d'adresse → contenu) et
/// comprend les requêtes `Range`, comme les serveurs d'Archive.org.
struct Server {
    url: String,
    hits: Arc<AtomicUsize>,
}

fn serve(files: Vec<(String, Vec<u8>)>) -> Server {
    let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
    let port = server.server_addr().to_ip().unwrap().port();
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = hits.clone();
    thread::spawn(move || {
        for req in server.incoming_requests() {
            counter.fetch_add(1, Ordering::Relaxed);
            let Some((_, body)) = files.iter().find(|(p, _)| *p == req.url()) else {
                let _ = req.respond(tiny_http::Response::empty(404));
                continue;
            };
            let range = req
                .headers()
                .iter()
                .find(|h| h.field.equiv("Range"))
                .and_then(|h| h.value.as_str().strip_prefix("bytes="))
                .and_then(|r| r.split_once('-'))
                .and_then(|(a, z)| Some((a.parse::<usize>().ok()?, z.parse::<usize>().ok()?)));
            let resp = match range {
                Some((a, z)) if z < body.len() => {
                    let header = tiny_http::Header::from_bytes(
                        "Content-Range",
                        format!("bytes {a}-{z}/{}", body.len()),
                    )
                    .unwrap();
                    tiny_http::Response::from_data(body[a..=z].to_vec())
                        .with_status_code(206)
                        .with_header(header)
                }
                _ => tiny_http::Response::from_data(body.clone()),
            };
            let _ = req.respond(resp);
        }
    });
    Server {
        url: format!("http://127.0.0.1:{port}"),
        hits,
    }
}

fn temp(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("veldra-web-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn lit_les_sources_web() {
    let a = data(20_000, 1);
    let t = torrent(
        "film libre",
        &[("Film é.mp4", &a), ("doc/notes.txt", b"bonjour")],
        Value::List(vec![
            b("https://archive.org/download/"),
            b("ftp://exemple.org/x"),
            b("http://ia800.us.archive.org/1/items"),
        ]),
    );
    let l = layout(&t).unwrap().unwrap();
    assert_eq!(l.seeds.len(), 2, "seules les adresses http(s) sont gardées");
    assert!(l.multi);
    assert_eq!(l.total, 20_007);
    assert_eq!(l.hashes.len(), 2);
    assert_eq!(
        l.url(&l.seeds[0], &l.files[0]),
        "https://archive.org/download/film%20libre/Film%20%C3%A9.mp4"
    );
    assert_eq!(
        l.url(&l.seeds[1], &l.files[1]),
        "http://ia800.us.archive.org/1/items/film%20libre/doc/notes.txt"
    );
    assert_eq!(l.files[1].disk, PathBuf::from("doc").join("notes.txt"));

    // Un seul fichier : l'adresse est celle du fichier, sauf si elle finit par « / ».
    let mut info = BTreeMap::new();
    info.insert(b"name".to_vec(), b("a.iso"));
    info.insert(b"length".to_vec(), Value::Int(3));
    info.insert(b"piece length".to_vec(), Value::Int(PIECE as i64));
    info.insert(b"pieces".to_vec(), Value::Bytes(sha1(b"abc").to_vec()));
    let mut root = BTreeMap::new();
    root.insert(b"info".to_vec(), Value::Dict(info));
    root.insert(b"url-list".to_vec(), b("https://miroir.org/a.iso"));
    let single = bencode::encode(&Value::Dict(root.clone()));
    let l = layout(&single).unwrap().unwrap();
    assert!(!l.multi);
    assert_eq!(l.url(&l.seeds[0], &l.files[0]), "https://miroir.org/a.iso");
    assert_eq!(
        l.url("https://miroir.org/iso/", &l.files[0]),
        "https://miroir.org/iso/a.iso"
    );

    // Morceaux démesurés (.torrent piégé) : refusé.
    let mut huge = root.clone();
    if let Some(Value::Dict(info)) = huge.get_mut(b"info".as_slice()) {
        info.insert(b"piece length".to_vec(), Value::Int(1 << 40));
    }
    assert!(layout(&bencode::encode(&Value::Dict(huge))).is_err());

    root.remove(b"url-list".as_slice());
    assert_eq!(layout(&bencode::encode(&Value::Dict(root))).unwrap(), None);
}

#[test]
fn morceaux_a_cheval_sur_deux_fichiers() {
    let (a, c) = (data(PIECE + 100, 1), data(PIECE, 2));
    let t = torrent("x", &[("a", &a), ("b", b""), ("c", &c)], b("http://h/"));
    let l = layout(&t).unwrap().unwrap();
    assert_eq!(l.hashes.len(), 3);
    assert_eq!(
        l.segments(1),
        vec![
            Segment {
                file: 0,
                start: PIECE as u64,
                len: 100
            },
            Segment {
                file: 2,
                start: 0,
                len: PIECE as u64 - 100
            },
        ]
    );
    assert_eq!(l.piece_len(2), 100);
    assert_eq!(l.wanted_pieces(None), vec![0, 1, 2]);
    assert_eq!(l.wanted_pieces(Some(&[0])), vec![0, 1]);
    assert_eq!(l.wanted_pieces(Some(&[2])), vec![1, 2]);
}

/// Deux sources dont une morte, un morceau déjà sur le disque, un fichier
/// modifié sur le site : tout le reste arrive, vérifié, et rien de faux
/// n'est écrit.
#[test]
fn complete_depuis_les_sources_web() {
    let dir = temp("run");
    let (a, m, z) = (
        data(3 * PIECE + 500, 1),
        data(PIECE / 2, 2),
        data(2 * PIECE, 3),
    );
    let t = torrent(
        "item",
        &[("a.mp4", &a), ("meta.xml", &m), ("z/b.ogv", &z)],
        b("http://exemple/"),
    );
    let mut changed = m.clone();
    changed[3] ^= 0xff;
    let server = serve(vec![
        ("/items/item/a.mp4".into(), a.clone()),
        ("/items/item/meta.xml".into(), changed),
        ("/items/item/z/b.ogv".into(), z.clone()),
    ]);
    let mut l = layout(&t).unwrap().unwrap();
    // Source morte en premier : elle est écartée après quelques échecs.
    l.seeds = vec![
        "http://127.0.0.1:9/".into(),
        format!("{}/items", server.url),
    ];
    let l = Arc::new(l);
    // Le premier morceau est déjà là (reçu d'un pair avant).
    write_piece(&l, &dir, 0, &a[..PIECE]).unwrap();
    assert!(piece_on_disk(&l, &dir, 0));

    let job = Arc::new(Job::new(l.total, "127.0.0.1".into(), 0));
    let rt = tokio::runtime::Runtime::new().unwrap();
    let pieces = l.wanted_pieces(None);
    let outcome = rt.block_on(run(
        http_client().unwrap(),
        l.clone(),
        dir.clone(),
        pieces.clone(),
        job.clone(),
    ));
    // meta.xml (modifié) est dans le morceau 3 : jamais écrit.
    assert_eq!(
        outcome,
        Outcome {
            written: 4,
            stale: 1,
            failed: 0
        }
    );
    assert!(!outcome.complete());
    for p in pieces {
        assert_eq!(piece_on_disk(&l, &dir, p), p != 3, "morceau {p}");
    }
    assert_eq!(
        std::fs::read(dir.join("z").join("b.ogv")).unwrap()[PIECE..],
        z[PIECE..]
    );
    assert_eq!(job.done(), l.total - l.piece_len(3));
    assert!(server.hits.load(Ordering::Relaxed) > 0);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn annule_proprement() {
    let dir = temp("annule");
    let a = data(4 * PIECE, 5);
    let t = torrent("item", &[("a", &a)], b("http://exemple/"));
    let server = serve(vec![("/item/a".into(), a)]);
    let mut l = layout(&t).unwrap().unwrap();
    l.seeds = vec![format!("{}/", server.url)];
    let job = Arc::new(Job::new(l.total, String::new(), 0));
    job.cancel();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let outcome = rt.block_on(run(
        http_client().unwrap(),
        Arc::new(l),
        dir.clone(),
        vec![0, 1, 2, 3],
        job,
    ));
    assert_eq!(outcome, Outcome::default());
    assert_eq!(server.hits.load(Ordering::Relaxed), 0);
    let _ = std::fs::remove_dir_all(dir);
}

/// De bout en bout avec le moteur : personne ne partage, le superviseur
/// passe aux sources web, puis le moteur revérifie et termine.
#[test]
fn le_superviseur_termine_un_torrent_sans_pairs() {
    let root = temp("moteur");
    let (a, c) = (data(5 * PIECE + 123, 7), data(PIECE * 2, 8));
    let t = torrent(
        "item",
        &[("film.mp4", &a), ("affiche.jpg", &c)],
        b("http://exemple/"),
    );
    let server = serve(vec![
        ("/download/item/film.mp4".into(), a.clone()),
        ("/download/item/affiche.jpg".into(), c.clone()),
    ]);
    let mut root_dict = match bencode::decode(&t).unwrap() {
        Value::Dict(d) => d,
        _ => unreachable!(),
    };
    root_dict.insert(
        b"url-list".to_vec(),
        b(&format!("{}/download/", server.url)),
    );
    let t = bencode::encode(&Value::Dict(root_dict));

    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut settings = veldra_core::settings::Settings {
        download_dir: root.join("dl"),
        ..Default::default()
    };
    settings.network.torrent_port = 0;
    let engine = Engine::start_in(
        rt.handle().clone(),
        &settings,
        Vec::new(),
        root.join("torrents"),
    )
    .unwrap();
    let opts = AddTorrentOptions {
        initial_peers: Some(vec![([127, 0, 0, 1], 9).into()]),
        overwrite: true,
        ..Default::default()
    };
    let added = rt
        .block_on(
            engine
                .session
                .add_torrent(AddTorrent::from_bytes(t), Some(opts)),
        )
        .unwrap()
        .into_handle()
        .unwrap();
    let hash = added.info_hash().as_string();
    let state = |h: &str| engine.list().into_iter().find(|t| t.id == h).unwrap();
    let wait = |f: &dyn Fn() -> bool, secs: u64| {
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if f() {
                return true;
            }
            thread::sleep(Duration::from_millis(200));
        }
        false
    };
    assert!(wait(&|| state(&hash).state == "actif", 30));

    let limits = Limits {
        max_active: 4,
        reserve_bytes: 0,
        free_bytes: None,
        download_bps: 0,
        web: true,
    };
    let start = Instant::now();
    tick(&engine, &limits, start);
    assert_eq!(state(&hash).web_host, None, "pas encore de source web");
    // Une minute plus tard, toujours rien : les sources web prennent le relais.
    tick(&engine, &limits, start + WEB_AFTER + Duration::from_secs(1));
    assert!(
        wait(&|| state(&hash).state == "termine", 60),
        "pas terminé : {:?}",
        state(&hash).state
    );
    let out = root.join("dl").join("item");
    assert_eq!(std::fs::read(out.join("film.mp4")).unwrap(), a);
    assert_eq!(std::fs::read(out.join("affiche.jpg")).unwrap(), c);
    assert!(engine.watch().holds.is_empty(), "mise de côté levée");
    assert!(engine.watch().web.is_empty());

    drop(engine);
    rt.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}

/// Un arrêt du service pendant le rajout au moteur : le téléchargement est
/// repris au démarrage suivant au lieu de disparaître.
#[test]
fn rajout_interrompu_repris_au_demarrage() {
    let root = temp("reprise");
    let a = data(3 * PIECE, 9);
    let t = torrent("item", &[("film.mp4", &a)], b("http://exemple/"));
    let out = root.join("dl").join("item");
    let l = layout(&t).unwrap().unwrap();
    for p in 0..l.hashes.len() {
        write_piece(&l, &out, p, &a[p * PIECE..(p + 1) * PIECE]).unwrap();
    }
    let dir = root.join("torrents");
    let saved = Saved::new(&dir, "aa");
    saved.write(&t, &out).unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let mut settings = veldra_core::settings::Settings {
        download_dir: root.join("dl"),
        ..Default::default()
    };
    settings.network.torrent_port = 0;
    let engine = Engine::start_in(rt.handle().clone(), &settings, Vec::new(), dir.clone()).unwrap();
    let list = engine.list();
    assert_eq!(list.len(), 1, "repris au démarrage");
    let id = list[0].id.clone();
    let end = Instant::now() + Duration::from_secs(30);
    while Instant::now() < end && engine.list()[0].state != "termine" {
        thread::sleep(Duration::from_millis(200));
    }
    assert_eq!(engine.list()[0].state, "termine");
    assert!(!saved.torrent.exists(), "fichiers de reprise effacés");
    assert_eq!(id.len(), 40);
    drop(engine);
    rt.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}

/// Essai réel sur un torrent d'Archive.org (réseau nécessaire) :
/// `VELDRA_WEB_ITEM=<identifiant> cargo test -p veldrad essai_reel -- --ignored --nocapture`
#[test]
#[ignore]
fn essai_reel_archive_org() {
    let item = std::env::var("VELDRA_WEB_ITEM").unwrap_or_else(|_| "Penal_Code_1932".into());
    let dir = temp("reel");
    let rt = tokio::runtime::Runtime::new().unwrap();
    let client = reqwest::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .unwrap();
    let url = format!("https://archive.org/download/{item}/{item}_archive.torrent");
    let bytes = rt
        .block_on(async { client.get(&url).send().await?.bytes().await })
        .unwrap();
    let l = Arc::new(layout(&bytes).unwrap().expect("sources web"));
    println!(
        "{} fichiers, {} octets, sources {:?}",
        l.files.len(),
        l.total,
        l.seeds
    );
    let job = Arc::new(Job::new(l.total, host_of(&l.seeds[0]), 0));
    let started = Instant::now();
    let outcome = rt.block_on(run(
        client,
        l.clone(),
        dir.clone(),
        l.wanted_pieces(None),
        job.clone(),
    ));
    println!(
        "{outcome:?} en {:?}, {} / {} octets vérifiés",
        started.elapsed(),
        job.done(),
        l.total
    );
    assert!(outcome.written > 0);
    assert_eq!(outcome.failed, 0);
    let _ = std::fs::remove_dir_all(dir);
}
