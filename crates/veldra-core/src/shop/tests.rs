//! Essais du cœur de la Boutique.

use super::*;

const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF, 0xE0, 0, 0x10];

fn body(id: &Identity) -> ItemBody {
    ItemBody {
        id: "0123456789abcdef0123456789abcdef".into(),
        form: Form::Image,
        name: "Aurore".into(),
        description: "Un ciel du nord.".into(),
        tags: vec!["ciel".into()],
        version: 1,
        package_sha256: "a".repeat(64),
        package_size: 1000,
        mime: "image/png".into(),
        preview_hex: hex::encode(JPEG),
        publisher: id.public_key_hex(),
        publisher_name: "alice".into(),
        published_at: 1,
        magnet: None,
        platforms: Vec::new(),
        software_version: String::new(),
        content_sha256: None,
        screenshots: Vec::new(),
        permissions: Vec::new(),
    }
}

#[test]
fn signature_verified() {
    let id = Identity::generate();
    let item = body(&id).sign(&id).unwrap();
    assert!(item.verify());
    assert!(is_hex(&new_id(), 32));
    let json = serde_json::to_string(&item).unwrap();
    assert!(!json.contains("magnet"));
    let back: Item = serde_json::from_str(&json).unwrap();
    assert!(back.verify());
    let mut forged = item.clone();
    forged.body.name = "Autre".into();
    assert!(!forged.verify());
}

#[test]
fn bounded_fields() {
    let id = Identity::generate();
    let cases: Vec<fn(&mut ItemBody)> = vec![
        |b| b.id = "xyz".into(),
        |b| b.name = String::new(),
        |b| b.name = "a".repeat(61),
        |b| b.description = "a".repeat(501),
        |b| b.tags = vec!["t".into(); 6],
        |b| b.version = 0,
        |b| b.mime = "image/gif".into(),
        |b| b.mime = "image/svg+xml".into(),
        |b| b.package_size = MAX_FILE + 1,
        |b| b.preview_hex = hex::encode(b"<svg>"),
        |b| b.magnet = Some("magnet:?xt=urn:btih:ab".into()),
    ];
    for change in cases {
        let mut b = body(&id);
        change(&mut b);
        assert!(b.sign(&id).is_err());
    }
    let mut scene = body(&id);
    scene.form = Form::Scene;
    scene.mime = "application/json".into();
    scene.package_size = 5000;
    assert!(scene.clone().sign(&id).is_err());
    scene.package_size = 200;
    assert!(scene.sign(&id).is_ok());
}

#[test]
fn software() {
    let id = Identity::generate();
    let mut b = body(&id);
    b.form = Form::Software;
    b.package_sha256 = String::new();
    b.package_size = 0;
    b.mime = String::new();
    assert_eq!(b.clone().sign(&id).unwrap_err(), "lien magnet invalide");
    b.magnet = Some("magnet:?xt=urn:btih:abcd".into());
    b.platforms = vec!["linux".into(), "windows".into()];
    b.software_version = "1.2.0".into();
    b.description = "a".repeat(1500);
    assert!(b.clone().sign(&id).unwrap().verify());
    b.screenshots = vec!["b".repeat(64)];
    assert!(b.clone().sign(&id).is_err());
    b.package_sha256 = "b".repeat(64);
    b.package_size = 500;
    b.mime = "image/webp".into();
    assert!(b.clone().sign(&id).is_ok());
    b.platforms = vec!["linux".into(), "linux".into()];
    assert!(b.sign(&id).is_err());
}

#[test]
fn packets() {
    assert!(check_package(Form::Image, "image/png", b"\x89PNG\r\n\x1a\nxx").is_ok());
    assert!(check_package(Form::Image, "image/png", JPEG).is_err());
    assert!(check_package(Form::Image, "image/webp", b"RIFF\0\0\0\0WEBPVP8 ").is_ok());
    assert!(check_package(Form::Gif, "image/gif", b"GIF89a....").is_ok());
    assert!(check_package(Form::Video, "video/webm", &[0x1A, 0x45, 0xDF, 0xA3, 1]).is_ok());
    assert!(check_package(Form::Video, "video/mp4", b"\0\0\0\x18ftypmp42").is_ok());
    assert!(check_package(Form::Image, "image/svg+xml", b"<svg/>").is_err());
    assert!(check_package(Form::Image, "image/png", b"").is_err());
    let scene = br##"{"scene":"essaim","colors":["#000000","#ffffff","#123456","#abcdef","#A0B1C2"],"speed":1.5}"##;
    assert!(check_package(Form::Scene, "application/json", scene).is_ok());
    let fast = br##"{"scene":"essaim","colors":["#000000","#ffffff","#123456","#abcdef","#A0B1C2"],"speed":9}"##;
    assert!(check_package(Form::Scene, "application/json", fast).is_err());
    let extra = br##"{"scene":"flux","colors":["#000000","#ffffff","#123456","#abcdef","#A0B1C2"],"speed":1,"js":"x"}"##;
    assert!(check_package(Form::Scene, "application/json", extra).is_err());
}
