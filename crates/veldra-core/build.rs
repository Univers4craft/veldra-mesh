//! Numéro de version de la compilation : date du dernier commit (secondes
//! depuis 1970) et son identifiant. Deux versions se comparent par la date ;
//! sans git (archive des sources), le numéro vaut 0 et la version ne sera
//! jamais publiée comme mise à jour.

use std::process::Command;

fn git(args: &[&str]) -> Option<String> {
    let out = Command::new("git").args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
}

fn main() {
    let build = git(&["log", "-1", "--format=%ct"]).unwrap_or_else(|| "0".into());
    let commit = git(&["rev-parse", "--short=12", "HEAD"]).unwrap_or_default();
    let notes = git(&["log", "-1", "--format=%s"])
        .unwrap_or_default()
        .replace(['\n', '\r'], " ");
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
    }
    println!("cargo:rerun-if-changed=createur.pub");
    println!("cargo:rerun-if-changed=signature-maj.pub");
    println!("cargo:rerun-if-changed=build.rs");
}
