//! Essais de bout en bout du moteur sur la machine : un PC qui partage, un
//! PC qui télécharge, reliés en local. Arrêt brutal en plein
//! téléchargement, liste des torrents abîmée, morceau corrompu sur le
//! disque, file d'attente et disque plein.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use librqbit::{AddTorrent, AddTorrentOptions};
use veldra_core::settings::Settings;

use super::supervisor::{tick, Limits};
use super::Engine;
use crate::maketorrent::{create, Progress};

const MB: usize = 1024 * 1024;

fn settings(root: &Path, down_kib: u32) -> Settings {
    let mut s = Settings {
        download_dir: root.join("dl"),
        download_limit_kib: down_kib,
        ..Default::default()
    };
    s.network.torrent_port = 0;
    s
}

/// Contenu varié (chaque morceau a sa propre empreinte).
fn content(dir: &Path, name: &str, size: usize) -> PathBuf {
    let folder = dir.join(name);
    std::fs::create_dir_all(&folder).unwrap();
    let data: Vec<u8> = (0..size)
        .map(|i| (i * 31 % 251) as u8 ^ (i >> 20) as u8)
        .collect();
    std::fs::write(folder.join("video.mkv"), data).unwrap();
    folder
}

fn seeder_addr(engine: &Engine) -> std::net::SocketAddr {
    let port = engine
        .session
        .listen_addr()
        .expect("le partageur écoute")
        .port();
    ([127, 0, 0, 1], port).into()
}

fn add(
    rt: &tokio::runtime::Runtime,
    engine: &Engine,
    torrent: Vec<u8>,
    peer: std::net::SocketAddr,
    out: &Path,
) {
    let opts = AddTorrentOptions {
        output_folder: Some(out.to_string_lossy().into_owned()),
        initial_peers: Some(vec![peer]),
        overwrite: true,
        ..Default::default()
    };
    rt.block_on(
        engine
            .session
            .add_torrent(AddTorrent::from_bytes(torrent), Some(opts)),
    )
    .unwrap();
}

fn progress(engine: &Engine, hash: &str) -> (u64, bool) {
    let item = engine.list().into_iter().find(|t| t.id == hash).unwrap();
    (item.downloaded_bytes, item.state == "termine")
}

fn wait(mut done: impl FnMut() -> bool, secs: u64) -> bool {
    let end = Instant::now() + Duration::from_secs(secs);
    while Instant::now() < end {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

#[test]
fn resumes_after_abrupt_stop_and_damaged_list() {
    let root = std::env::temp_dir().join(format!("veldra-endurance-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = content(&root.join("src"), "Film", 24 * MB);
    let created = create(&folder, &Progress::default()).unwrap();
    let hash = hex::encode(created.info_hash);

    let rt_s = tokio::runtime::Runtime::new().unwrap();
    let seeder = Engine::start_in(
        rt_s.handle().clone(),
        &settings(&root.join("s"), 0),
        Vec::new(),
        root.join("s/torrents"),
    )
    .unwrap();
    rt_s.block_on(seeder.seed(&folder, Arc::new(Progress::default())))
        .unwrap();
    let peer = seeder_addr(&seeder);

    // 1. Téléchargement lent, coupé brutalement vers le tiers.
    let leech_dir = root.join("l/torrents");
    let out = root.join("l/dl");
    {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let leech = Engine::start_in(
            rt.handle().clone(),
            &settings(&root.join("l"), 3072),
            Vec::new(),
            leech_dir.clone(),
        )
        .unwrap();
        add(&rt, &leech, created.torrent.clone(), peer, &out);
        assert!(
            wait(|| progress(&leech, &hash).0 >= 6 * MB as u64, 60),
            "rien reçu"
        );
        // Octets comptés reçus ne veut pas dire déjà écrits : on attend
        // qu'ils soient sur le disque avant de tout couper.
        let on_disk = out.join("video.mkv");
        assert!(
            wait(
                || std::fs::metadata(&on_disk).is_ok_and(|m| m.len() > 1000),
                60
            ),
            "rien sur le disque"
        );
        rt.shutdown_background(); // pas d'arrêt propre
    }

    // 2. Liste des torrents tronquée et premier morceau abîmé sur le disque.
    let session = leech_dir.join("session.json");
    let raw = std::fs::read(&session).unwrap();
    std::fs::write(&session, &raw[..raw.len() / 2]).unwrap();
    let file = out.join("video.mkv");
    let mut partial = std::fs::read(&file).unwrap();
    partial[1000] ^= 0xff;
    std::fs::write(&file, partial).unwrap();

    // 3. Redémarrage : le service démarre, retrouve le téléchargement,
    //    revérifie, corrige le morceau abîmé et termine.
    let rt = tokio::runtime::Runtime::new().unwrap();
    let leech = Engine::start_in(
        rt.handle().clone(),
        &settings(&root.join("l"), 0),
        Vec::new(),
        leech_dir.clone(),
    )
    .unwrap();
    assert!(leech.has(&hash), "téléchargement perdu");
    assert!(leech_dir.join("session.json.illisible").exists());
    let h = leech
        .session
        .get(librqbit::api::TorrentIdOrHash::Hash(hash.parse().unwrap()))
        .unwrap();
    rt.block_on(h.wait_until_initialized()).unwrap();
    let kept = progress(&leech, &hash).0;
    assert!(kept > 0, "fichier partiel perdu");
    // Le moteur ne connaît le partageur que par le DHT : on le lui redonne.
    rt.block_on(leech.session.pause(&h)).unwrap();
    rt.block_on(leech.session.delete(
        librqbit::api::TorrentIdOrHash::Hash(hash.parse().unwrap()),
        false,
    ))
    .unwrap();
    add(&rt, &leech, created.torrent.clone(), peer, &out);
    assert!(wait(|| progress(&leech, &hash).1, 90), "pas terminé");
    let source = std::fs::read(folder.join("video.mkv")).unwrap();
    assert!(
        std::fs::read(&file).unwrap() == source,
        "fichier final différent de l'original"
    );

    drop(leech);
    rt.shutdown_background();
    drop(seeder);
    rt_s.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn queue_and_full_disk() {
    let root = std::env::temp_dir().join(format!("veldra-file-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let a = content(&root.join("src"), "A", 3 * MB);
    let b = content(&root.join("src"), "B", 5 * MB);
    let (ta, tb) = (
        create(&a, &Progress::default()).unwrap(),
        create(&b, &Progress::default()).unwrap(),
    );
    let (ha, hb) = (hex::encode(ta.info_hash), hex::encode(tb.info_hash));

    let rt = tokio::runtime::Runtime::new().unwrap();
    // Personne ne partage : les deux restent à 0 %, ce qui suffit ici.
    let engine = Engine::start_in(
        rt.handle().clone(),
        &settings(&root, 0),
        Vec::new(),
        root.join("torrents"),
    )
    .unwrap();
    let nobody: std::net::SocketAddr = ([127, 0, 0, 1], 9).into();
    add(&rt, &engine, ta.torrent, nobody, &root.join("dl"));
    add(&rt, &engine, tb.torrent, nobody, &root.join("dl"));
    let state = |h: &str| engine.list().into_iter().find(|t| t.id == h).unwrap();
    assert!(wait(
        || state(&ha).state == "actif" && state(&hb).state == "actif",
        30
    ));

    let roomy = Limits {
        max_active: 1,
        reserve_bytes: 0,
        free_bytes: Some(1 << 40),
        download_bps: 0,
        web: true,
    };
    tick(&engine, &roomy, Instant::now());
    assert_eq!(state(&ha).state, "actif");
    assert_eq!(state(&hb).state, "file");

    // Place pour A seulement : B attend le disque, avec ce qui manque.
    let tight = Limits {
        max_active: 5,
        reserve_bytes: 0,
        free_bytes: Some(4 * MB as u64),
        download_bps: 0,
        web: true,
    };
    tick(&engine, &tight, Instant::now());
    assert_eq!(state(&ha).state, "actif");
    let waiting = state(&hb);
    assert_eq!(
        (waiting.state, waiting.problem),
        ("disque", Some("espace_disque"))
    );
    assert_eq!(waiting.missing_bytes, Some(4 * MB as u64));
    assert!(
        engine.resume(&hb).is_err(),
        "reprise refusée tant que la place manque"
    );

    // La place revient : B repart tout seul.
    let roomy = Limits {
        max_active: 5,
        ..roomy
    };
    tick(&engine, &roomy, Instant::now());
    assert!(wait(|| state(&hb).state == "actif", 10));

    // Pause de l'utilisateur : jamais levée par le superviseur.
    engine.pause(&ha).unwrap();
    tick(&engine, &roomy, Instant::now());
    assert_eq!(state(&ha).state, "pause");

    drop(engine);
    rt.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}

/// Un téléchargement de `session.json` sans `.torrent` (fichier perdu)
/// figeait le démarrage : le moteur attendait ses métadonnées comme pour
/// un lien magnet. Il est maintenant mis de côté et recherché à part.
#[test]
fn startup_with_lost_torrent() {
    let root = std::env::temp_dir().join(format!("veldra-perdu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let dir = root.join("torrents");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(root.join("dl")).unwrap();
    let hash = "d06dec0000000000000000000000000000000001";
    let db = serde_json::json!({"torrents": {"0": {
        "info_hash": hash,
        "trackers": [],
        "output_folder": root.join("dl"),
        "only_files": null,
        "is_paused": false,
    }}});
    std::fs::write(dir.join("session.json"), serde_json::to_vec(&db).unwrap()).unwrap();
    // Données déjà reçues : elles ne doivent pas bouger.
    std::fs::write(root.join("dl").join("film.mkv"), b"deja recu").unwrap();

    let rt = tokio::runtime::Runtime::new().unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let (handle, settings, d) = (rt.handle().clone(), settings(&root, 0), dir.clone());
    std::thread::spawn(move || {
        let _ = tx.send(Engine::start_in(handle, &settings, Vec::new(), d));
    });
    let engine = rx
        .recv_timeout(Duration::from_secs(60))
        .expect("démarrage figé par un torrent sans .torrent")
        .unwrap();

    // Recherché en arrière-plan, visible dans la liste, annulable.
    assert!(engine.list().iter().any(|t| t.id == hash));
    assert!(dir.join("sans-fichier-torrent.json").exists());
    let kept: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("session.json")).unwrap()).unwrap();
    assert!(!kept.to_string().contains(hash));
    engine.remove(hash, false).unwrap();
    assert!(!dir.join("sans-fichier-torrent.json").exists());
    assert_eq!(
        std::fs::read(root.join("dl").join("film.mkv")).unwrap(),
        b"deja recu"
    );
    drop(engine);
    rt.shutdown_background();
    let _ = std::fs::remove_dir_all(root);
}
