//! The clocks the hash cache reads: a filesystem's own (the mtime of a file made there), on the
//! cache's filesystem and on the checkout's, which may differ (an NFS or SMB home, a checkout
//! on 9p or virtiofs, as under WSL or a Docker Desktop bind mount).

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Now by the filesystem's clock in `dir`: the mtime of a file made there. `None` when `dir`
/// can't be written.
pub(super) fn filesystem_now(dir: &Path) -> Option<u128> {
    let probe = dir.join(format!(".cigen-clock.{}", std::process::id()));
    let now = File::create(&probe)
        .and_then(|file| file.metadata())
        .and_then(|metadata| metadata.modified())
        .ok()
        .map(nanos);
    let _ = fs::remove_file(&probe);
    now
}

/// Where to read the checkout's clock: its git directory (a worktree's, through its `.git`
/// file), so no file appears among the checkout's own, or the checkout itself without one.
pub(super) fn checkout_clock_dir(root: &Path) -> PathBuf {
    let dot_git = root.join(".git");
    if dot_git.is_dir() {
        return dot_git;
    }
    fs::read_to_string(&dot_git)
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("gitdir:"))
                .map(|dir| root.join(dir.trim()))
        })
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| root.to_path_buf())
}

/// The run's start: the earlier of the cache's and the checkout's clocks, so a clock ahead on
/// either side can't make a file the run just changed look settled. The wall clock when
/// neither can be read.
pub(super) fn run_start(cache: Option<u128>, checkout: Option<u128>) -> u128 {
    match (cache, checkout) {
        (Some(cache), Some(checkout)) => cache.min(checkout),
        (Some(one), None) | (None, Some(one)) => one,
        (None, None) => {
            tracing::debug!(
                "Hash cache: neither the cache's directory nor the checkout can be written; using the wall clock"
            );
            nanos(SystemTime::now())
        }
    }
}

pub(super) fn nanos(time: SystemTime) -> u128 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos())
}
