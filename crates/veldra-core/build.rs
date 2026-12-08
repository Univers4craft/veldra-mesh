//! Numéro de version de la compilation : date du dernier commit (secondes
//! depuis 1970) et son identifiant. Deux versions se comparent par la date ;
//! sans git (archive des sources), le numéro vaut 0 et la version ne sera
//! jamais publiée comme mise à jour.
//!
//! Image Docker : le dossier `.git` n'est pas envoyé à la compilation ; la
//! date et l'identifiant du commit arrivent alors par `VELDRA_SOURCE_BUILD`
//! et `VELDRA_SOURCE_COMMIT` (voir le Dockerfile).

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

/// Version publiée (« 0.3.2 ») : `VELDRA_VERSION` si fournie (paquets
/// GitHub, qui la tirent de l'étiquette vX.Y.Z), sinon la dernière étiquette
/// vX.Y.Z du dépôt, sinon la version de Cargo.toml.
fn version() -> String {
    let valid = |v: &str| {
        let parts: Vec<&str> = v.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if let Ok(v) = std::env::var("VELDRA_VERSION") {
        let v = v.trim().trim_start_matches('v').to_owned();
        if valid(&v) {
            return v;
        }
    }
    git(&["describe", "--tags", "--abbrev=0", "--match", "v[0-9]*"])
        .map(|t| t.trim_start_matches('v').to_owned())
        .filter(|v| valid(v))
        .unwrap_or_else(|| std::env::var("CARGO_PKG_VERSION").unwrap_or_default())
}

/// Version du serveur (« 1.4.0 »), qui suit son propre rythme : étiquettes
/// `serveur-vX.Y.Z` (workflow « Serveur »). `VELDRA_SERVEUR_VERSION` si
/// fournie, sinon la dernière étiquette du dépôt, sinon vide (« pas encore
/// de version du serveur »).
fn server_version() -> String {
    let valid = |v: &str| {
        let parts: Vec<&str> = v.split('.').collect();
        parts.len() == 3
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 6 && p.bytes().all(|b| b.is_ascii_digit()))
    };
    if let Ok(v) = std::env::var("VELDRA_SERVEUR_VERSION") {
        let v = v.trim().trim_start_matches("serveur-v").to_owned();
        if valid(&v) {
            return v;
        }
    }
    git(&[
        "describe",
        "--tags",
        "--abbrev=0",
        "--match",
        "serveur-v[0-9]*",
    ])
    .map(|t| t.trim_start_matches("serveur-v").to_owned())
    .filter(|v| valid(v))
    .unwrap_or_default()
}

fn main() {
    let given = |name: &str, ok: fn(&u8) -> bool| {
        std::env::var(name)
            .ok()
            .map(|v| v.trim().to_owned())
            .filter(|v| !v.is_empty() && v.len() <= 40 && v.as_bytes().iter().all(ok))
    };
    let build = git(&["log", "-1", "--format=%ct"])
        .or_else(|| given("VELDRA_SOURCE_BUILD", u8::is_ascii_digit))
        .unwrap_or_else(|| "0".into());
    let commit = git(&["rev-parse", "--short=12", "HEAD"])
        .or_else(|| given("VELDRA_SOURCE_COMMIT", u8::is_ascii_hexdigit))
        .map(|c| c.chars().take(12).collect::<String>())
        .unwrap_or_default();
    let notes = git(&["log", "-1", "--format=%s"])
        .unwrap_or_default()
        .replace(['\n', '\r'], " ");
    println!("cargo:rustc-env=VELDRA_VERSION={}", version());
    println!("cargo:rerun-if-env-changed=VELDRA_VERSION");
    println!(
        "cargo:rustc-env=VELDRA_SERVEUR_VERSION={}",
        server_version()
    );
    println!("cargo:rerun-if-env-changed=VELDRA_SERVEUR_VERSION");
    println!("cargo:rerun-if-env-changed=VELDRA_SOURCE_BUILD");
    println!("cargo:rerun-if-env-changed=VELDRA_SOURCE_COMMIT");
    println!("cargo:rustc-env=VELDRA_BUILD={build}");
    println!("cargo:rustc-env=VELDRA_COMMIT={commit}");
    println!("cargo:rustc-env=VELDRA_NOTES={notes}");
    // Recalculé à chaque commit ou changement de branche.
    if let Some(dir) = git(&["rev-parse", "--absolute-git-dir"]) {
        println!("cargo:rerun-if-changed={dir}/HEAD");
        println!("cargo:rerun-if-changed={dir}/logs/HEAD");
    }
    if let Some(common) = git(&["rev-parse", "--path-format=absolute", "--git-common-dir"]) {
        println!("cargo:rerun-if-changed={common}/packed-refs");
        // Nouvelle étiquette vX.Y.Z : nouvelle version affichée.
        println!("cargo:rerun-if-changed={common}/refs/tags");
    }
    println!("cargo:rerun-if-changed=createur.pub");
    println!("cargo:rerun-if-changed=signature-maj.pub");
    println!("cargo:rerun-if-changed=build.rs");
}
