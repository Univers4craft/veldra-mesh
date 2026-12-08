//! Range dans le service les fichiers de l'interface (app/ui) : la page web
//! d'un serveur Docker ou NAS est la même interface que l'application.
//! Sans le dossier (sources partielles), la page web reste vide.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Dossiers et fichiers de l'interface à ne pas embarquer.
const SKIP: &[&str] = &["vendor", "tests", "dist"];

fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for path in entries {
        let rel = path.strip_prefix(root).unwrap_or(&path);
        if rel
            .components()
            .next()
            .is_some_and(|c| SKIP.contains(&c.as_os_str().to_string_lossy().as_ref()))
        {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, out);
        } else if matches!(
            path.extension().and_then(|e| e.to_str()),
            Some("html" | "js" | "mjs" | "css" | "svg" | "png" | "woff2" | "ico" | "json")
        ) {
            out.push(path);
        }
    }
}

fn main() {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/ui");
    println!("cargo:rerun-if-changed=../app/ui");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    // Un seul fichier (tout le contenu à la suite) et une table nom → place :
    // aucun chemin de cette machine n'entre dans la compilation, pour que le
    // service reste reproductible d'un dossier à l'autre.
    let mut blob = Vec::new();
    let mut code = String::from("pub static FILES: &[(&str, usize, usize)] = &[\n");
    if let Ok(root) = ui.canonicalize() {
        let mut files = Vec::new();
        walk(&root, &root, &mut files);
        for f in &files {
            let rel = f
                .strip_prefix(&root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            let data = std::fs::read(f).unwrap();
            let _ = writeln!(code, "    ({rel:?}, {}, {}),", blob.len(), data.len());
            blob.extend_from_slice(&data);
        }
    }
    code.push_str("];\npub static BLOB: &[u8] = include_bytes!(concat!(env!(\"OUT_DIR\"), \"/interface.bin\"));\n");
    std::fs::write(out.join("interface.bin"), &blob).unwrap();
    std::fs::write(out.join("interface.rs"), code).unwrap();
}
