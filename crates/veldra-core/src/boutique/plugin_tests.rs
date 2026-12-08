//! Essais des plugins : archive, manifeste, fichiers.

use super::*;
use crate::boutique::zip::{write, Archive};

const PAGE: &[u8] = b"<!doctype html><title>x</title><script src=\"app.js\"></script>";

fn manifest(extra: &str) -> Vec<u8> {
    format!(r#"{{"format":1,"name":"Mon plugin","version":"1.0.0"{extra}}}"#).into_bytes()
}

fn zip(manifest: &[u8], compress: bool) -> Vec<u8> {
    write(
        &[
            ("manifest.json", manifest),
            ("index.html", PAGE),
            ("app.js", b"console.log(1)"),
            ("img/icone.png", b"\x89PNG\r\n\x1a\n"),
        ],
        compress,
    )
}

#[test]
fn plugin_minimal_lu() {
    for compress in [false, true] {
        let bytes = zip(&manifest(""), compress);
        let m = read_manifest(&bytes).unwrap();
        assert_eq!(m.entry, "index.html");
        assert!(m.permissions.is_empty());
        let (mime, page) = read_file(&bytes, "index.html").unwrap();
        assert!(mime.starts_with("text/html"));
        assert_eq!(page, PAGE);
        assert_eq!(read_file(&bytes, "img/icone.png").unwrap().0, "image/png");
        assert!(read_file(&bytes, "absent.js").is_none());
        assert!(read_file(&bytes, "../manifest.json").is_none());
    }
}

#[test]
fn plugin_complet_lu() {
    let extra = r##","permissions":["menu","home","theme","storage"],
        "menu":{"title":"Mon outil","section":"files"},
        "home":{"title":"Mon widget","width":400,"height":300},
        "theme":{"--color-primary":"#ff3377","--radius-md":"8px"}"##;
    let m = read_manifest(&zip(&manifest(extra), true)).unwrap();
    assert_eq!(m.menu.unwrap().title, "Mon outil");
    assert_eq!(m.home.unwrap().width, 400);
    assert_eq!(m.theme.len(), 2);
}

#[test]
fn manifestes_refuses() {
    let bad = [
        r#","format":2"#,
        r#","permissions":["fichiers"]"#,
        r#","permissions":["menu"]"#,
        r#","menu":{"title":"x"}"#,
        r#","permissions":["menu","menu"],"menu":{"title":"x"}"#,
        r#","permissions":["menu"],"menu":{"title":"x","section":"ailleurs"}"#,
        r#","permissions":["menu"],"menu":{"title":"x","page":"absent.html"}"#,
        r#","permissions":["menu"],"menu":{"title":"x","page":"app.js"}"#,
        r#","entry":"app.js""#,
        r##","theme":{"--color-primary":"#fff"}"##,
        r#","permissions":["theme"],"theme":{"--color-primary":"red"}"#,
        r##","permissions":["theme"],"theme":{"--z":"#fff"}"##,
        r#","permissions":["theme"],"theme":{"--font-size-base":"40px"}"#,
        r#","permissions":["home"],"home":{"title":"x","width":5000}"#,
        r#","inconnu":true"#,
    ];
    for extra in bad {
        // « format » en double : le JSON strict le refuse aussi.
        assert!(
            read_manifest(&zip(&manifest(extra), false)).is_err(),
            "{extra}"
        );
    }
}

#[test]
fn archives_refusees() {
    let m = manifest("");
    assert!(read_manifest(b"PK pas une archive").is_err());
    assert!(read_manifest(&write(&[("index.html", PAGE)], false)).is_err());
    let exe = write(
        &[
            ("manifest.json", &m),
            ("index.html", PAGE),
            ("a.exe", b"MZ"),
        ],
        false,
    );
    assert!(read_manifest(&exe).is_err());
    let escape = write(
        &[
            ("manifest.json", &m),
            ("index.html", PAGE),
            ("../x.js", b"1"),
        ],
        false,
    );
    assert!(read_manifest(&escape).is_err());
    let back = write(
        &[
            ("manifest.json", &m),
            ("index.html", PAGE),
            ("a\\b.js", b"1"),
        ],
        false,
    );
    assert!(read_manifest(&back).is_err());
    // Une bombe : un fichier qui grossit au-delà de la limite.
    let huge = vec![0u8; (crate::boutique::zip::MAX_ENTRY + 1) as usize];
    let bomb = write(
        &[
            ("manifest.json", &m),
            ("index.html", PAGE),
            ("a.txt", &huge),
        ],
        true,
    );
    assert!(bomb.len() < 200_000);
    assert!(read_manifest(&bomb).is_err());
    // Contenu abîmé : le CRC le voit.
    let mut broken = zip(&m, false);
    let at = broken.windows(6).position(|w| w == b"consol").unwrap();
    broken[at] = b'K';
    assert!(Archive::parse(&broken).unwrap().read("app.js").is_err());
}

#[test]
fn valeurs_de_theme() {
    assert!(theme_value_ok("--color-text", "#a1b2c3"));
    assert!(theme_value_ok("--color-text", "#a1b2c3ff"));
    assert!(!theme_value_ok("--color-text", "url(x)"));
    assert!(theme_value_ok("--radius-lg", "0.5rem"));
    assert!(!theme_value_ok("--radius-lg", "1e3px"));
    assert!(theme_value_ok("--font-size-base", "16px"));
    assert!(!theme_value_ok("--font-size-base", "8px"));
}

#[test]
fn dossier_racine_accepte() {
    let m = manifest("");
    let bytes = write(
        &[
            ("mon-plugin/manifest.json", &m),
            ("mon-plugin/index.html", PAGE),
        ],
        true,
    );
    assert!(read_manifest(&bytes).is_ok());
    assert_eq!(read_file(&bytes, "index.html").unwrap().1, PAGE);
    let mac = write(
        &[
            ("p/manifest.json", &m),
            ("p/index.html", PAGE),
            ("p/.DS_Store", b"x"),
            ("__MACOSX/p/._index.html", b"x"),
        ],
        false,
    );
    assert!(read_manifest(&mac).is_ok());
    let mixed = write(
        &[
            ("a/manifest.json", &m),
            ("a/index.html", PAGE),
            ("b.txt", b"1"),
        ],
        true,
    );
    assert!(read_manifest(&mixed).is_err());
}

/// Les exemples d'intégration de docs/exemples-plugins (#63) sont des
/// plugins valides, permission « shares » comprise.
#[test]
fn exemples_d_integration_valides() {
    macro_rules! exemple {
        ($dir:literal) => {{
            let files: [(&str, &[u8]); 5] = [
                (
                    "manifest.json",
                    include_bytes!(concat!(
                        "../../../../docs/exemples-plugins/",
                        $dir,
                        "/manifest.json"
                    )),
                ),
                (
                    "index.html",
                    include_bytes!(concat!(
                        "../../../../docs/exemples-plugins/",
                        $dir,
                        "/index.html"
                    )),
                ),
                (
                    "style.css",
                    include_bytes!(concat!(
                        "../../../../docs/exemples-plugins/",
                        $dir,
                        "/style.css"
                    )),
                ),
                (
                    "js/veldra.js",
                    include_bytes!(concat!(
                        "../../../../docs/exemples-plugins/",
                        $dir,
                        "/js/veldra.js"
                    )),
                ),
                (
                    "js/app.js",
                    include_bytes!(concat!(
                        "../../../../docs/exemples-plugins/",
                        $dir,
                        "/js/app.js"
                    )),
                ),
            ];
            write(&files, true)
        }};
    }
    let news = read_manifest(&exemple!("nouveautes-catalogue")).unwrap();
    assert!(!can_leak(&news.permissions));
    let done = read_manifest(&exemple!("fin-de-telechargement")).unwrap();
    assert!(done.permissions.iter().any(|p| p == "shares"));
    assert!(!can_leak(&done.permissions));
    // Jellyfin parle à internet et voit les téléchargements : jamais de
    // mise à jour automatique.
    let jellyfin = read_manifest(&exemple!("lecteur-jellyfin")).unwrap();
    assert!(can_leak(&jellyfin.permissions));
}
