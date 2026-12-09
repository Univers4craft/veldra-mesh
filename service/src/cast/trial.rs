//! Essai de bout en bout avec une fausse télé DLNA. Il faut une adresse
//! privée sur ce PC (la fausse télé y écoute) : lancé à la main avec
//! `VELDRA_TELE_IP=192.168.x.y cargo test -p veldrad cast::essai -- --ignored`.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpStream};
use std::sync::{Arc, Mutex};

use librqbit::{AddTorrent, AddTorrentOptions};
use veldra_core::settings::Settings;

use crate::maketorrent::{create, Progress};
use crate::torrent::Engine;

#[test]
#[ignore]
fn sends_a_video_to_a_fake_tv() {
    let ip: Ipv4Addr = std::env::var("VELDRA_TELE_IP")
        .expect("VELDRA_TELE_IP")
        .parse()
        .unwrap();
    let root = std::env::temp_dir().join(format!("veldra-tele-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let folder = root.join("src/Film");
    std::fs::create_dir_all(&folder).unwrap();
    let data: Vec<u8> = (0..5_000_000u32).map(|i| (i % 251) as u8).collect();
    std::fs::write(folder.join("film.mp4"), &data).unwrap();
    let created = create(&folder, &Progress::default()).unwrap();
    let hash = hex::encode(created.info_hash);
    let settings = |dir: &str| {
        let mut s = Settings {
            download_dir: root.join(dir),
            ..Default::default()
        };
        s.network.torrent_port = 0;
        s
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    let engine = Engine::start_in(
        rt.handle().clone(),
        &settings("dl"),
        Vec::new(),
        root.join("t"),
    )
    .unwrap();
    // Le fichier est déjà là : le moteur le vérifie et le trouve complet.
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

    // Fausse télé : description UPnP et commandes SOAP enregistrées.
    let tv = tiny_http::Server::http((ip, 0)).unwrap();
    let port = tv.server_addr().to_ip().unwrap().port();
    let soap = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = soap.clone();
    std::thread::spawn(move || {
        for mut r in tv.incoming_requests() {
            let mut body = String::new();
            let _ = r.as_reader().read_to_string(&mut body);
            let reply = if r.url() == "/desc.xml" {
                "<root><device><friendlyName>Télé d'essai</friendlyName><UDN>uuid:essai</UDN><serviceList><service><serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType><controlURL>/av</controlURL></service></serviceList></device></root>".to_owned()
            } else {
                seen.lock().unwrap().push(body);
                "<ok/>".to_owned()
            };
            let _ = r.respond(tiny_http::Response::from_string(reply));
        }
    });

    let found = super::discover::describe(&format!("http://{ip}:{port}/desc.xml")).unwrap();
    assert_eq!(found.name, "Télé d'essai");
    super::remember(std::slice::from_ref(&found));
    let name = super::send(&engine, found, &hash, 0, None).unwrap();
    assert_eq!(name, "Télé d'essai");

    let calls = soap.lock().unwrap().clone();
    let set = calls
        .iter()
        .find(|c| c.contains("SetAVTransportURI"))
        .expect("adresse envoyée");
    assert!(
        calls.iter().any(|c| c.contains("<u:Play")),
        "lecture lancée"
    );
    let start = set.find("<CurrentURI>").unwrap() + "<CurrentURI>".len();
    let url = &set[start..set[start..].find('<').unwrap() + start];
    assert!(url.starts_with(&format!("http://{ip}:")), "{url}");

    // La télé lit un passage du milieu.
    let parsed = url::Url::parse(url).unwrap();
    let mut s = TcpStream::connect((ip, parsed.port().unwrap())).unwrap();
    write!(
        s,
        "GET {} HTTP/1.1\r\nHost: x\r\nRange: bytes=1000000-1000099\r\nConnection: close\r\n\r\n",
        parsed.path()
    )
    .unwrap();
    let mut raw = Vec::new();
    s.read_to_end(&mut raw).unwrap();
    let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&raw[..split]);
    assert!(head.starts_with("HTTP/1.1 206"), "{head}");
    assert!(head.contains("bytes 1000000-1000099/5000000"));
    assert_eq!(&raw[split + 4..], &data[1_000_000..1_000_100]);

    // Une adresse inventée est refusée.
    let mut s = TcpStream::connect((ip, parsed.port().unwrap())).unwrap();
    write!(
        s,
        "GET /{}/film.mp4 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n",
        "0".repeat(32)
    )
    .unwrap();
    let mut raw = String::new();
    s.read_to_string(&mut raw).unwrap();
    assert!(raw.starts_with("HTTP/1.1 404"), "{raw}");
    let _ = std::fs::remove_dir_all(&root);
}
