//! The simulator's state directory (`mockci-*` in the system temp directory), deleted when the
//! simulator drops. A process that's killed never drops it, so each one is marked with its
//! owner's process id, and a new simulator deletes the ones whose owner is no longer running.

use anyhow::Result;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

const PREFIX: &str = "mockci-";
/// The file in a state directory that names the process that will delete it.
const OWNER: &str = "owner";

/// A new state directory. With `keep` it isn't deleted on drop, and has no owner, so no later
/// simulator deletes it either.
pub fn create(keep: bool) -> Result<TempDir> {
    sweep(&std::env::temp_dir());
    let mut dir = tempfile::Builder::new().prefix(PREFIX).tempdir()?;
    if keep {
        dir.disable_cleanup(true);
    } else {
        std::fs::write(dir.path().join(OWNER), std::process::id().to_string())?;
    }
    Ok(dir)
}

/// A job's temporary directories, deleted when the job ends, however it ends: GitHub empties
/// `RUNNER_TEMP` after every job, and a CircleCI job's container takes its `/tmp` with it. Each
/// job that installs cigen leaves its archive and binary there (about 190 MB for a debug
/// build), so a simulator that kept them for every run filled a small `/tmp`. With `keep`
/// (`MOCKCI_KEEP`) they stay, for inspection.
pub(crate) struct JobTemp {
    dirs: Vec<PathBuf>,
    keep: bool,
}

impl JobTemp {
    pub(crate) fn new(dirs: impl IntoIterator<Item = PathBuf>, keep: bool) -> Self {
        Self {
            dirs: dirs.into_iter().collect(),
            keep,
        }
    }
}

impl Drop for JobTemp {
    fn drop(&mut self) {
        if self.keep {
            return;
        }
        for dir in &self.dirs {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}

/// Deletes the state directories in `parent` whose owner has died. One with no owner file is
/// kept: it may still be starting, it was kept on purpose, or an older mockci made it.
pub fn sweep(parent: &Path) {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        if !entry.file_name().to_string_lossy().starts_with(PREFIX) {
            continue;
        }
        let Ok(owner) = std::fs::read_to_string(entry.path().join(OWNER)) else {
            continue;
        };
        if owner.trim().parse().is_ok_and(|pid: u32| !running(pid)) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Whether a process with this id is running (`kill -0`). If it can't tell, it says yes, so
/// nothing in use is deleted.
fn running(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .map_or(true, |status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The id of a process that has exited.
    fn dead_pid() -> u32 {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        pid
    }

    fn state_dir(parent: &Path, name: &str, owner: Option<String>) -> std::path::PathBuf {
        let dir = parent.join(name);
        std::fs::create_dir_all(dir.join("runs/1-1/job")).unwrap();
        if let Some(owner) = owner {
            std::fs::write(dir.join(OWNER), owner).unwrap();
        }
        dir
    }

    #[test]
    fn a_dead_owners_directory_is_deleted_and_the_rest_kept() {
        let parent = tempfile::tempdir().unwrap();
        let dead = state_dir(parent.path(), "mockci-dead", Some(dead_pid().to_string()));
        let live = state_dir(
            parent.path(),
            "mockci-live",
            Some(std::process::id().to_string()),
        );
        let unowned = state_dir(parent.path(), "mockci-kept", None);
        let other = state_dir(parent.path(), "other-dead", Some(dead_pid().to_string()));
        sweep(parent.path());
        assert!(!dead.exists());
        assert!(live.exists());
        assert!(unowned.exists());
        assert!(other.exists());
    }

    #[test]
    fn a_job_temp_is_deleted_when_dropped_unless_kept() {
        let parent = tempfile::tempdir().unwrap();
        let dir = parent.path().join("tmp");
        for keep in [false, true] {
            std::fs::create_dir_all(dir.join("cigen/bin")).unwrap();
            drop(JobTemp::new([dir.clone()], keep));
            assert_eq!(dir.exists(), keep, "keep: {keep}");
        }
    }

    #[test]
    fn a_new_state_directory_names_its_owner_unless_kept() {
        let dir = create(false).unwrap();
        let owner = std::fs::read_to_string(dir.path().join(OWNER)).unwrap();
        assert_eq!(owner, std::process::id().to_string());

        let kept = create(true).unwrap();
        assert!(!kept.path().join(OWNER).exists());
        let path = kept.path().to_path_buf();
        drop(kept);
        assert!(path.exists());
        std::fs::remove_dir_all(path).unwrap();
    }
}
