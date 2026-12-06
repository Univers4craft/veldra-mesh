//! Aucun programme externe lancé sans `veldra_core::process::command`.
//!
//! Sous Windows, un `Command::new` oublié ouvre une fenêtre de console à
//! chaque lancement : des fenêtres qui clignotent toutes les minutes. Ce test
//! relit les sources de l'appli, du service et des crates, et refuse tout
//! `Command::new` en dehors de `process.rs`.

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn aucun_command_new_hors_de_process() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut files = Vec::new();
    for dir in ["app/src-tauri/src", "service/src", "crates"] {
        rust_files(&root.join(dir), &mut files);
    }
    assert!(
        files.iter().any(|f| f.ends_with("service/src/main.rs")),
        "sources du service introuvables"
    );
    let allowed = |f: &Path| {
        f.ends_with("veldra-core/src/process.rs")
            || f.ends_with("build.rs")
            || f.ends_with("tests/sans_console.rs")
    };
    let mut found = Vec::new();
    for file in files.iter().filter(|f| !allowed(f)) {
        let text = std::fs::read_to_string(file).unwrap();
        for (n, line) in text.lines().enumerate() {
            let code = line.split("//").next().unwrap_or_default();
            if code.contains("Command::new(") {
                found.push(format!("{}:{}", file.display(), n + 1));
            }
        }
    }
    assert!(
        found.is_empty(),
        "utilisez veldra_core::process::command (pas de fenêtre de console sous Windows) :\n{}",
        found.join("\n")
    );
}
