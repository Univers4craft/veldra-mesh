//! Private files: readable only by the system user.

use std::fs;
use std::io::Write;
use std::path::Path;

#[cfg(unix)]
pub fn create_private(path: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
}

#[cfg(not(unix))]
pub fn create_private(path: &Path) -> std::io::Result<fs::File> {
    // On Windows, the application data folder (%APPDATA%) is
    // already reserved for the user.
    fs::File::create(path)
}

/// Atomic write of a private file: temporary file, then rename.
pub fn write_private(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = create_private(&tmp)?;
        f.write_all(content)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}
