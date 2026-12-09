//! Essai de bout en bout de la lecture pendant le téléchargement : un PC
//! qui partage, un PC qui télécharge lentement et lit la fin du fichier
//! avant d'avoir le reste (le moteur fait venir ces morceaux en priorité).

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use librqbit::{AddTorrent, AddTorrentOptions};
use veldra_core::settings::Settings;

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

#[test]
fn reads_end_of_a_not_yet_received_video() {
    let root = std::env::temp_dir().join(format!("veldra-lecture-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("src/Film");
    std::fs::create_dir_all(&folder).unwrap();
    let data: Vec<u8> = (0..16 * MB)
        .map(|i| (i * 31 % 251) as u8 ^ (i >> 20) as u8)
        .collect();
    std::fs::write(folder.join("video.mkv"), &data).unwrap();
    std::fs::write(folder.join("notes.exe"), b"MZ").unwrap();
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
    let port = seeder.session.listen_addr().unwrap().port();

    let rt = tokio::runtime::Runtime::new().unwrap();
    // 1 Mio/s : le fichier entier prendrait 16 s.
    let leech = Engine::start_in(
        rt.handle().clone(),
        &settings(&root.join("l"), 1024),
        Vec::new(),
        root.join("l/torrents"),
    )
    .unwrap();
    let opts = AddTorrentOptions {
        output_folder: Some(root.join("l/dl").to_string_lossy().into_owned()),
        initial_peers: Some(vec![([127, 0, 0, 1], port).into()]),
        overwrite: true,
        ..Default::default()
    };
    rt.block_on(
        leech
            .session
            .add_torrent(AddTorrent::from_bytes(created.torrent), Some(opts)),
    )
    .unwrap();

    let files = leech.files(&hash).unwrap();
    let video = files
        .iter()
        .find(|f| f.path.ends_with("video.mkv"))
        .unwrap();
    assert_eq!(video.kind, "video");
    let exe = files
        .iter()
        .find(|f| f.path.ends_with("notes.exe"))
        .unwrap();
    assert!(
        leech.read_file(&hash, exe.index, 0, None).is_err(),
        "un .exe ne doit jamais être servi"
    );

    let item = leech.list().into_iter().find(|t| t.id == hash).unwrap();
    let main = item.main_file.unwrap();
    assert_eq!(
        (main.index, main.kind, main.ready),
        (video.index, "video", false)
    );

    let started = Instant::now();
    let start = (data.len() - 300_000) as u64;
    let chunk = leech.read_file(&hash, video.index, start, None).unwrap();
    assert_eq!(chunk.total, data.len() as u64);
    assert_eq!(chunk.mime, "video/x-matroska");
    assert_eq!(chunk.bytes, data[start as usize..]);
    let progress = leech
        .list()
        .into_iter()
        .find(|t| t.id == hash)
        .unwrap()
        .progress;
    assert!(
        progress < 0.9,
        "la fin a été lue avant le reste ({progress})"
    );
    eprintln!(
        "fin lue en {:?}, {:.0} % reçus",
        started.elapsed(),
        progress * 100.0
    );

    let chunk = leech
        .read_file(&hash, video.index, 1000, Some(1999))
        .unwrap();
    assert_eq!(chunk.bytes, data[1000..2000]);

    let detail = leech.detail(&hash).unwrap();
    assert!(detail.pieces_total > 0 && detail.pieces_have > 0);
    assert!(!detail.map.is_empty());
    assert_eq!(detail.files.len(), 2);
    let _ = std::fs::remove_dir_all(&root);
}
