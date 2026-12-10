//! Installation of a received version: the new files replace those
//! of the install folder (next to `veldrad`). The old file is
//! first renamed (`.ancien`), which Windows allows even for a
//! running program, then the new one takes its place.

use std::fs;
use std::path::{Path, PathBuf};

use veldra_core::release::Package;

use super::store::Store;

const OLD: &str = "ancien";
const NEW: &str = "nouveau";
/// Server: the previous version, kept for "Revert to the previous
/// version" (and the automatic rollback of the Docker container).
pub const PREVIOUS: &str = "precedent";
/// Docker container: version that did not start, set aside by the
/// launcher.
pub const REFUSED: &str = "refusee";

/// Install folder, or `None` when this PC must not update
/// by itself: version built by hand (cargo `target` folder), or
/// installed by a system package (.deb, .rpm, AppImage) in a folder
/// the user cannot modify.
pub fn install_dir() -> Option<PathBuf> {
    // Docker container: the image binaries belong to root; the
    // received versions go on the data volume (see
    // outils/docker/veldra-docker.sh, which launches the most recent of the two).
    if let Some(dir) = std::env::var_os("VELDRA_INSTALL_DIR").map(PathBuf::from) {
        let _ = fs::create_dir_all(&dir);
        return (dir.is_absolute() && writable(&dir)).then_some(dir);
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    let compiled = dir.components().any(|c| c.as_os_str() == "target");
    (!compiled && writable(&dir)).then_some(dir)
}

fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".veldra-essai-{}", std::process::id()));
    let ok = fs::File::create(&probe).is_ok();
    let _ = fs::remove_file(&probe);
    ok
}

pub fn install(store: &Store, package: &Package, dir: &Path) -> std::io::Result<()> {
    // Everything is prepared before touching anything.
    for f in &package.files {
        let source = store
            .file(&f.sha256)
            .ok_or_else(|| std::io::Error::other(format!("{} manquant", f.name)))?;
        let staged = with_suffix(&dir.join(&f.name), NEW);
        fs::copy(source, &staged)?;
        make_executable(&staged)?;
    }
    let mut done: Vec<PathBuf> = Vec::new();
    for f in &package.files {
        let target = dir.join(&f.name);
        if let Err(e) = swap(&target) {
            for t in done.iter().rev() {
                let _ = restore(t);
            }
            return Err(e);
        }
        done.push(target);
    }
    #[cfg(target_os = "macos")]
    reseal(dir);
    Ok(())
}

/// Server: keeps a copy of the running program (`veldrad.precedent`)
/// before installing a new version.
pub fn keep_previous(dir: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let target = with_suffix(&dir.join(service_name()), PREVIOUS);
    let staged = with_suffix(&target, NEW);
    fs::copy(&exe, &staged)?;
    make_executable(&staged)?;
    fs::rename(staged, target)
}

/// Server: puts the previous version back in place of the running one.
/// Returns false if there is none.
pub fn restore_previous(dir: &Path) -> std::io::Result<bool> {
    let target = dir.join(service_name());
    let previous = with_suffix(&target, PREVIOUS);
    if !previous.exists() {
        return Ok(false);
    }
    let old = with_suffix(&target, OLD);
    let _ = fs::remove_file(&old);
    if target.exists() {
        fs::rename(&target, &old)?;
    }
    fs::rename(previous, &target)?;
    Ok(true)
}

/// A previous version is kept.
pub fn has_previous(dir: &Path) -> bool {
    with_suffix(&dir.join(service_name()), PREVIOUS).exists()
}

/// Docker container: number of the version set aside by the launcher because
/// it did not start (the file is removed after reading).
pub fn take_refused(dir: &Path) -> Option<u64> {
    let path = with_suffix(&dir.join(service_name()), REFUSED);
    if !path.exists() {
        return None;
    }
    let build = veldra_core::process::command(&path)
        .arg("build-id")
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .and_then(|t| t.trim().parse().ok());
    let _ = fs::remove_file(&path);
    build
}

fn service_name() -> String {
    format!("veldrad{}", std::env::consts::EXE_SUFFIX)
}

/// macOS: the replaced binaries no longer match the seal of
/// the application ("Veldra Mesh.app"). It is therefore signed again, without
/// identity ("ad hoc" signature, as at build time), with the
/// `codesign` tool shipped with macOS. The old binaries are removed first:
/// codesign refuses extra files in Contents/MacOS. The running
/// processes keep their copy open until restart.
#[cfg(target_os = "macos")]
fn reseal(dir: &Path) {
    let Some(bundle) = dir
        .ends_with("Contents/MacOS")
        .then(|| dir.parent().and_then(Path::parent))
        .flatten()
    else {
        return;
    };
    cleanup(dir);
    let ok = veldra_core::process::command("/usr/bin/codesign")
        .args(["--force", "--deep", "--sign", "-"])
        .arg(bundle)
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        eprintln!(
            "mise à jour : nouvelle signature de {} impossible",
            bundle.display()
        );
    }
}

fn swap(target: &Path) -> std::io::Result<()> {
    let old = with_suffix(target, OLD);
    let _ = fs::remove_file(&old);
    if target.exists() {
        fs::rename(target, &old)?;
    }
    fs::rename(with_suffix(target, NEW), target)
}

fn restore(target: &Path) -> std::io::Result<()> {
    let old = with_suffix(target, OLD);
    if old.exists() {
        let _ = fs::remove_file(target);
        fs::rename(old, target)?;
    }
    Ok(())
}

/// At startup: the files left by the previous update.
pub fn cleanup(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(&format!(".{OLD}")) || name.ends_with(&format!(".{NEW}")) {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{suffix}"));
    path.with_file_name(name)
}

#[cfg(unix)]
fn make_executable(path: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_: &Path) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use veldra_core::release::ReleaseFile;

    #[test]
    fn replaces_the_files() {
        let data = tempfile::tempdir().unwrap();
        let dir = tempfile::tempdir().unwrap();
        let store = Store::new(data.path().to_path_buf());
        let sha = veldra_core::release::sha256_hex(b"nouveau");
        store.receive(&sha, 7, &b"nouveau"[..]).unwrap();
        fs::write(dir.path().join("veldrad"), b"ancien").unwrap();
        let package = Package {
            platform: "test".into(),
            files: vec![ReleaseFile {
                name: "veldrad".into(),
                sha256: sha,
                size: 7,
            }],
        };
        install(&store, &package, dir.path()).unwrap();
        assert_eq!(fs::read(dir.path().join("veldrad")).unwrap(), b"nouveau");
        cleanup(dir.path());
        assert!(!dir.path().join("veldrad.ancien").exists());
    }
}
