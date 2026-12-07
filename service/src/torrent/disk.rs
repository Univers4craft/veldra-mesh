//! Place sur le disque et limites du système pour le moteur torrent.

use std::path::Path;

/// Place libre (pour l'utilisateur) sur le disque qui contient `path`. Le
/// dossier peut ne pas encore exister : on remonte au premier parent présent.
pub fn available(path: &Path) -> Option<u64> {
    let mut dir = Some(path);
    while let Some(d) = dir {
        if d.exists() {
            return fs4::available_space(d).ok();
        }
        dir = d.parent();
    }
    None
}

/// Taille du disque qui contient `path`.
pub fn total(path: &Path) -> Option<u64> {
    let mut dir = Some(path);
    while let Some(d) = dir {
        if d.exists() {
            return fs4::total_space(d).ok();
        }
        dir = d.parent();
    }
    None
}

/// Taille totale des fichiers d'un dossier (sans suivre les liens).
pub fn dir_size(path: &Path) -> u64 {
    walkdir::WalkDir::new(path)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// Nombre de fichiers ouverts visé : chaque fichier d'un torrent actif et
/// chaque connexion en consomment un, et la limite par défaut de Linux
/// (1024) est vite atteinte avec quelques gros torrents.
#[cfg(unix)]
const WANTED_FILES: u64 = 65_536;

/// Relève la limite de fichiers ouverts du processus, sans dépasser le
/// plafond fixé par le système.
#[cfg(unix)]
pub fn raise_open_files_limit() {
    // SAFETY: getrlimit/setrlimit ne lisent et n'écrivent que la structure
    // passée, qui vit sur la pile pendant l'appel.
    unsafe {
        let mut lim = libc::rlimit {
            rlim_cur: 0,
            rlim_max: 0,
        };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut lim) != 0 {
            return;
        }
        let wanted = (WANTED_FILES as libc::rlim_t).min(lim.rlim_max);
        if lim.rlim_cur < wanted {
            lim.rlim_cur = wanted;
            if libc::setrlimit(libc::RLIMIT_NOFILE, &lim) != 0 {
                eprintln!("limite de fichiers ouverts inchangée");
            }
        }
    }
}

/// Windows n'impose pas de petite limite aux fichiers ouverts.
#[cfg(not(unix))]
pub fn raise_open_files_limit() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn place_libre_d_un_dossier_absent() {
        let missing = std::env::temp_dir().join("veldra-absent/a/b");
        assert!(available(&missing).is_some_and(|n| n > 0));
    }
}
