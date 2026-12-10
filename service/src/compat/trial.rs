//! Real trial with FFmpeg (skipped if it is not installed): an HEVC MKV
//! with its AC3 becomes a playable H.264 + AAC MP4.

use std::time::{Duration, Instant};

use librqbit::{AddTorrent, AddTorrentOptions};
use veldra_core::settings::Settings;

use crate::maketorrent::{create, Progress};
use crate::torrent::Engine;

#[test]
fn converts_hevc_mkv_to_playable_mp4() {
    if super::install::tool("ffmpeg").is_none() {
        eprintln!("FFmpeg missing: trial skipped");
        return;
    }
    let root = std::env::temp_dir().join(format!("veldra-compat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("src/Film");
    std::fs::create_dir_all(&folder).unwrap();
    let mkv = folder.join("film.mkv");
    let made = veldra_core::process::command("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc=duration=3:size=320x240:rate=25",
            "-f",
            "lavfi",
            "-i",
            "sine=duration=3",
            "-c:v",
            "libx265",
            "-pix_fmt",
            "yuv420p10le",
            "-c:a",
            "ac3",
            "-metadata:s:a:0",
            "language=fre",
        ])
        .arg(&mkv)
        .status()
        .unwrap();
    if !made.success() {
        eprintln!("FFmpeg without libx265: trial skipped");
        return;
    }
    let created = create(&folder, &Progress::default()).unwrap();
    let hash = hex::encode(created.info_hash);
    let mut settings = Settings {
        download_dir: root.join("dl"),
        ..Default::default()
    };
    settings.network.torrent_port = 0;
    let rt = tokio::runtime::Runtime::new().unwrap();
    let engine =
        Engine::start_in(rt.handle().clone(), &settings, Vec::new(), root.join("t")).unwrap();
    let opts = AddTorrentOptions {
        output_folder: Some(folder.to_string_lossy().into_owned()),
        overwrite: true,
        ..Default::default()
    };
    rt.block_on(
        engine
            .session()
            .add_torrent(AddTorrent::from_bytes(created.torrent), Some(opts)),
    )
    .unwrap();
    let end = Instant::now() + Duration::from_secs(20);
    while !engine.file_on_disk(&hash, 0).unwrap().1 && Instant::now() < end {
        std::thread::sleep(Duration::from_millis(200));
    }

    let s = super::status(&engine, &hash, 0, "fr").unwrap();
    assert_eq!(
        (s.state, s.plan),
        ("a_faire", Some(super::probe::Plan::Video))
    );
    super::start(&engine, &hash, 0, "fr").unwrap();
    let end = Instant::now() + Duration::from_secs(120);
    loop {
        let s = super::status(&engine, &hash, 0, "fr").unwrap();
        assert!(s.state != "erreur", "{:?}", s.error);
        if s.state == "pret" {
            break;
        }
        assert!(Instant::now() < end, "trop long");
        std::thread::sleep(Duration::from_millis(300));
    }
    let out = super::ready(&hash, 0, "fr").unwrap();
    let p = super::probe::probe(&out, "fr").unwrap();
    assert_eq!(
        p.plan,
        super::probe::Plan::Direct,
        "la copie doit être lisible telle quelle"
    );
    let chunk = crate::torrent::files::read_ready(&out, 0, Some(99)).unwrap();
    assert_eq!(chunk.bytes.len(), 100);
    let _ = std::fs::remove_dir_all(&root);
}
