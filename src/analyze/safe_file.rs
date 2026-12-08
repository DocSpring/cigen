//! Reading and writing the repository's files without following a link swapped in after a check.
//! A read opens the file itself, never through a link (`O_NOFOLLOW`) and never waiting on a FIFO
//! (`O_NONBLOCK`), then checks what it opened is a regular file and reads at most the limit. A
//! write goes to a new file beside the target and renames it over: a link or a hard link at the
//! target is replaced, never written through.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

/// The regular file at `path`, at most `limit` bytes, or why not, in words for a report.
pub fn read(path: &Path, limit: u64) -> Result<Vec<u8>, String> {
    let file = open(path).map_err(|error| format!("can't read it: {error}"))?;
    let meta = file
        .metadata()
        .map_err(|error| format!("can't read it: {error}"))?;
    if !meta.file_type().is_file() {
        return Err(
            "it isn't a regular file (a link, or a device): cigen reads only regular files".into(),
        );
    }
    let too_big = |size: u64| format!("it's {size} bytes, over cigen's limit of {limit}");
    if meta.len() > limit {
        return Err(too_big(meta.len()));
    }
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("can't read it: {error}"))?;
    if bytes.len() as u64 > limit {
        return Err(too_big(bytes.len() as u64));
    }
    Ok(bytes)
}

#[cfg(unix)]
fn open(path: &Path) -> std::io::Result<File> {
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
}

#[cfg(not(unix))]
fn open(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

/// Replaces `path` with `text`: written to a new file in the same directory, then renamed over
/// it, keeping the permissions of the regular file it replaces.
pub fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(".cigen-")
        .tempfile_in(dir)?;
    temp.write_all(text.as_bytes())?;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() => {
            temp.as_file().set_permissions(meta.permissions())?
        }
        _ => default_permissions(temp.as_file())?,
    }
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// A new file's permissions: what `std::fs::write` gives one under the usual umask.
#[cfg(unix)]
fn default_permissions(file: &File) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(0o644))
}

#[cfg(not(unix))]
fn default_permissions(_: &File) -> std::io::Result<()> {
    Ok(())
}

#[cfg(test)]
mod tests;
