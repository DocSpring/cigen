//! Reading and writing the repository's files without following a link swapped in after a check.
//! A read opens the file itself, never through a link (`O_NOFOLLOW`) and never waiting on a FIFO
//! (`O_NONBLOCK`), then checks what it opened is a regular file and reads at most the limit. A
//! write goes to a new file beside the target and renames it over: a link or a hard link at the
//! target is replaced, never written through.

use std::fs::File;
use std::io::Read;
#[cfg(not(unix))]
use std::io::Write;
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

/// Replaces `path`, which must be under `root`, with `text`: written to a new file beside it,
/// then renamed over it. On Unix every directory from `root` down is opened without following
/// a link ([`at`]); the file keeps the mode (and, where allowed, the owner) of the regular file
/// it replaces, and a new one gets `0666` less the umask. Replacing needs a writable directory:
/// a writable file in a read-only one can't be updated.
pub fn replace(root: &Path, path: &Path, text: &str) -> std::io::Result<()> {
    let outside = || {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "the path isn't inside the repository",
        )
    };
    let relative = path.strip_prefix(root).map_err(|_| outside())?;
    let normal = |part: std::path::Component| {
        matches!(
            part,
            std::path::Component::Normal(_) | std::path::Component::CurDir
        )
    };
    if !relative.components().all(normal) {
        return Err(outside());
    }
    replace_under(root, relative, text)
}

#[cfg(unix)]
fn replace_under(root: &Path, relative: &Path, text: &str) -> std::io::Result<()> {
    at::replace(root, relative, text)
}

#[cfg(not(unix))]
fn replace_under(root: &Path, relative: &Path, text: &str) -> std::io::Result<()> {
    let path = root.join(relative);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let dir = path.parent().unwrap_or(root);
    let mut temp = tempfile::Builder::new()
        .prefix(".cigen-")
        .tempfile_in(dir)?;
    temp.write_all(text.as_bytes())?;
    if let Ok(meta) = std::fs::symlink_metadata(&path) {
        if meta.file_type().is_file() {
            temp.as_file().set_permissions(meta.permissions())?;
        }
    }
    temp.persist(&path).map_err(|error| error.error)?;
    Ok(())
}

#[cfg(unix)]
mod at;

#[cfg(test)]
mod tests;
