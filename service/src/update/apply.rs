//! Installation d'une version reçue : les nouveaux fichiers remplacent ceux
//! du dossier d'installation (à côté de `veldrad`). L'ancien fichier est
//! d'abord renommé (`.ancien`), ce que Windows autorise même pour un
//! programme en cours d'exécution, puis le nouveau prend sa place.

use std::fs;
use std::path::{Path, PathBuf};

use veldra_core::release::Package;

use super::store::Store;

const OLD: &str = "ancien";
const NEW: &str = "nouveau";
/// Serveur : la version d'avant, gardée pour « Revenir à la version
/// précédente » (et le retour automatique du conteneur Docker).
pub const PREVIOUS: &str = "precedent";
/// Conteneur Docker : version qui ne démarrait pas, mise de côté par le
/// lanceur.
pub const REFUSED: &str = "refusee";

/// Dossier d'installation, ou `None` quand ce PC ne doit pas se mettre à
/// jour seul : version compilée à la main (dossier `target` de cargo), ou
/// installée par un paquet du système (.deb, .rpm, AppImage) dans un dossier
/// que l'utilisateur ne peut pas modifier.
pub fn install_dir() -> Option<PathBuf> {
    // Conteneur Docker : les binaires de l'image appartiennent à root ; les
    // versions reçues vont sur le volume des données (voir
    // outils/docker/veldra-docker.sh, qui lance la plus récente des deux).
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
    // Tout est préparé avant de toucher à quoi que ce soit.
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

/// Serveur : garde une copie du programme en cours (`veldrad.precedent`)
/// avant d'installer une nouvelle version.
pub fn keep_previous(dir: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let target = with_suffix(&dir.join(service_name()), PREVIOUS);
    let staged = with_suffix(&target, NEW);
    fs::copy(&exe, &staged)?;
    make_executable(&staged)?;
    fs::rename(staged, target)
}

/// Serveur : remet la version précédente à la place de la version en cours.
/// Renvoie faux s'il n'y en a pas.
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

/// Une version précédente est gardée.
pub fn has_previous(dir: &Path) -> bool {
    with_suffix(&dir.join(service_name()), PREVIOUS).exists()
}

/// Conteneur Docker : numéro de la version mise de côté par le lanceur parce
/// qu'elle ne démarrait pas (le fichier est retiré après lecture).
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

/// macOS : les binaires remplacés ne correspondent plus au sceau de
/// l'application (« Veldra Mesh.app »). Elle est donc signée à nouveau, sans
/// identité (signature « ad hoc », comme à la compilation), avec l'outil
/// `codesign` fourni avec macOS. Les anciens binaires sont retirés d'abord :
/// codesign refuse des fichiers en trop dans Contents/MacOS. Les processus
/// en cours gardent leur copie ouverte jusqu'au redémarrage.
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

/// Au démarrage : les fichiers laissés par la mise à jour précédente.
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
    fn remplace_les_fichiers() {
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
