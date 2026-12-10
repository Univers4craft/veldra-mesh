//! Disk space and system limits for the torrent engine.

use std::path::Path;

/// Free space (for the user) on the disk that contains `path`. The
/// folder may not exist yet: we go up to the first existing parent.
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

/// Size of the disk that contains `path`.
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

/// Total size of the files of a folder (without following links).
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

/// Target number of open files: each file of an active torrent and
/// each connection use one, and Linux's default limit
/// (1024) is quickly reached with a few big torrents.
#[cfg(unix)]
const WANTED_FILES: u64 = 65_536;

/// Raises the process's open files limit, without exceeding the
/// ceiling set by the system.
#[cfg(unix)]
pub fn raise_open_files_limit() {
    // SAFETY: getrlimit/setrlimit only read and write the structure
    // passed, which lives on the stack during the call.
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
                eprintln!("open files limit unchanged");
            }
        }
    }
}

/// Windows does not impose a small limit on open files.
#[cfg(not(unix))]
pub fn raise_open_files_limit() {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_space_of_a_missing_folder() {
        let missing = std::env::temp_dir().join("veldra-absent/a/b");
        assert!(available(&missing).is_some_and(|n| n > 0));
    }
}
