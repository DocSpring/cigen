//! Replacing a file under the repository's root through directory handles (#402): each part of
//! the path is opened from the one before without following a link (`openat` with
//! `O_NOFOLLOW`), and the new file is made and renamed inside the last one (`openat` with
//! `O_EXCL`, `renameat`). A directory swapped for a link while cigen writes is refused rather than
//! followed out of the repository, and a write that fails removes its temp file.

use std::ffi::{CString, OsStr};
use std::fs::File;
use std::io::{Error, ErrorKind, Result, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

/// Replaces `relative` under `root` with `text`, making missing directories (as `mkdir -p`
/// would, with the umask). An existing regular file keeps its mode, and its owner where the
/// user may keep it; a new one gets `0666` less the umask, as `std::fs::write` gives.
pub fn replace(root: &Path, relative: &Path, text: &str) -> Result<()> {
    // `super::replace` refused every part but a name and `.`.
    let parts: Vec<&OsStr> = relative
        .components()
        .filter_map(|part| match part {
            Component::Normal(part) => Some(part),
            _ => None,
        })
        .collect();
    let Some((name, parents)) = parts.split_last() else {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "the path names no file",
        ));
    };
    // The root is the repository as given: following a link to it is the user's choice.
    let mut dir = open_dir(libc::AT_FDCWD, root.as_os_str(), true)?;
    for part in parents {
        dir = child_dir(&dir, part)?;
    }
    write_in(&dir, name, text)
}

fn c_name(name: &OsStr) -> Result<CString> {
    CString::new(name.as_bytes())
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "a NUL in a path"))
}

fn open_dir(at: libc::c_int, name: &OsStr, follow: bool) -> Result<OwnedFd> {
    let name = c_name(name)?;
    let mut flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC;
    if !follow {
        flags |= libc::O_NOFOLLOW;
    }
    // SAFETY: `name` is a NUL-terminated string that outlives the call.
    let fd = unsafe { libc::openat(at, name.as_ptr(), flags) };
    if fd < 0 {
        return Err(Error::last_os_error());
    }
    // SAFETY: `fd` was just opened and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// The directory `name` inside `dir`, made if it's missing; a link there is refused.
fn child_dir(dir: &OwnedFd, name: &OsStr) -> Result<OwnedFd> {
    match open_dir(dir.as_raw_fd(), name, false) {
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let c = c_name(name)?;
            // SAFETY: `c` is a NUL-terminated string that outlives the call.
            if unsafe { libc::mkdirat(dir.as_raw_fd(), c.as_ptr(), 0o777) } < 0 {
                let error = Error::last_os_error();
                if error.kind() != ErrorKind::AlreadyExists {
                    return Err(error);
                }
            }
            open_dir(dir.as_raw_fd(), name, false)
        }
        other => other,
    }
}

/// The regular file `name` in `dir`, as it is now, if there is one.
fn regular_file(dir: &OwnedFd, name: &CString) -> Option<libc::stat> {
    let mut stat = std::mem::MaybeUninit::<libc::stat>::uninit();
    // SAFETY: `name` is NUL-terminated and `stat` is large enough for the result.
    let ok = unsafe {
        libc::fstatat(
            dir.as_raw_fd(),
            name.as_ptr(),
            stat.as_mut_ptr(),
            libc::AT_SYMLINK_NOFOLLOW,
        )
    } == 0;
    // SAFETY: fstatat filled `stat` when it returned 0.
    let stat = ok.then(|| unsafe { stat.assume_init() })?;
    (stat.st_mode & libc::S_IFMT == libc::S_IFREG).then_some(stat)
}

fn write_in(dir: &OwnedFd, name: &OsStr, text: &str) -> Result<()> {
    let name = c_name(name)?;
    let existing = regular_file(dir, &name);
    let (temp, file) = create_temp(dir)?;
    let mut file = file;
    let written = (|| {
        file.write_all(text.as_bytes())?;
        if let Some(stat) = existing {
            // Owner first: changing it clears the set-id bits the mode then restores. Only
            // root may give a file away, so keeping the owner is best effort.
            // SAFETY: `file` is an open descriptor.
            let _ = unsafe { libc::fchown(file.as_raw_fd(), stat.st_uid, stat.st_gid) };
            // SAFETY: as above.
            if unsafe { libc::fchmod(file.as_raw_fd(), stat.st_mode & 0o7777) } < 0 {
                return Err(Error::last_os_error());
            }
        }
        // SAFETY: both names are NUL-terminated, and `dir` is an open directory.
        let renamed = unsafe {
            libc::renameat(
                dir.as_raw_fd(),
                temp.as_ptr(),
                dir.as_raw_fd(),
                name.as_ptr(),
            )
        };
        if renamed < 0 {
            return Err(Error::last_os_error());
        }
        Ok(())
    })();
    if written.is_err() {
        // SAFETY: `temp` is NUL-terminated, and `dir` is an open directory.
        unsafe { libc::unlinkat(dir.as_raw_fd(), temp.as_ptr(), 0) };
    }
    written
}

/// A new file in `dir` that no one else made (`O_EXCL`), named `.cigen-…`.
fn create_temp(dir: &OwnedFd) -> Result<(CString, File)> {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |time| time.subsec_nanos());
    for attempt in 0..64u32 {
        let temp = c_name(OsStr::new(&format!(
            ".cigen-{:x}-{nanos:x}-{attempt}",
            std::process::id()
        )))?;
        let flags =
            libc::O_WRONLY | libc::O_CREAT | libc::O_EXCL | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        // SAFETY: `temp` is NUL-terminated; the mode is passed as the C varargs expect.
        let fd =
            unsafe { libc::openat(dir.as_raw_fd(), temp.as_ptr(), flags, 0o666 as libc::c_uint) };
        if fd >= 0 {
            // SAFETY: `fd` was just opened and nothing else owns it.
            return Ok((temp, unsafe { File::from_raw_fd(fd) }));
        }
        let error = Error::last_os_error();
        if error.kind() != ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    Err(Error::new(
        ErrorKind::AlreadyExists,
        "no free temp file name",
    ))
}
