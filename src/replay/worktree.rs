//! A temporary worktree to check each replayed commit out in, so the user's own working tree is
//! never touched. It's registered with the repository, so replay removes it when it finishes,
//! when it's interrupted (Ctrl-C or SIGTERM stop it between commits), and, if a replay was
//! killed outright, at the start of the next one.

use super::history::git;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// The prefix of the temporary directory each replay worktree is in.
const PREFIX: &str = "cigen-replay-";

/// A detached worktree of `repo` in a temporary directory, removed when dropped. It's locked
/// with the replay's process id, so a later replay can tell a worktree left by a killed replay
/// from one another replay is still using.
pub struct Worktree {
    repo: PathBuf,
    path: PathBuf,
    _dir: TempDir,
}

impl Worktree {
    pub fn new(repo: &Path, sha: &str) -> Result<Self> {
        clear_stale(repo)?;
        let dir = tempfile::Builder::new()
            .prefix(PREFIX)
            .tempdir()
            .context("creating a temporary directory for the replay worktree")?;
        let path = dir.path().join("tree");
        git(
            repo,
            &[
                "worktree".into(),
                "add".into(),
                "--quiet".into(),
                "--detach".into(),
                "--lock".into(),
                "--reason".into(),
                lock_reason(std::process::id()),
                path.display().to_string(),
                sha.into(),
            ],
        )?;
        Ok(Self {
            repo: repo.to_path_buf(),
            path,
            _dir: dir,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn checkout(&self, sha: &str) -> Result<()> {
        git(
            &self.path,
            &[
                "checkout".into(),
                "--quiet".into(),
                "--force".into(),
                "--detach".into(),
                sha.into(),
            ],
        )?;
        Ok(())
    }
}

impl Drop for Worktree {
    fn drop(&mut self) {
        // Best effort: if this fails, the next replay clears it.
        remove(&self.repo, &self.path);
    }
}

fn lock_reason(pid: u32) -> String {
    format!("cigen replay (pid {pid})")
}

/// Removes the worktrees earlier replays left behind: those in a `cigen-replay-*` directory whose
/// replay is no longer running.
fn clear_stale(repo: &Path) -> Result<()> {
    let list = git(
        repo,
        &["worktree".into(), "list".into(), "--porcelain".into()],
    )?;
    for block in list.split("\n\n") {
        let mut path = None;
        let mut reason = None;
        for line in block.lines() {
            if let Some(rest) = line.strip_prefix("worktree ") {
                path = Some(PathBuf::from(rest));
            } else if let Some(rest) = line.strip_prefix("locked") {
                reason = Some(rest.trim().to_string());
            }
        }
        let Some(path) = path.filter(|path| is_replay_worktree(path)) else {
            continue;
        };
        if reason.as_deref().and_then(pid).is_some_and(running) {
            continue;
        }
        remove(repo, &path);
    }
    git(repo, &["worktree".into(), "prune".into()])?;
    Ok(())
}

fn is_replay_worktree(path: &Path) -> bool {
    path.parent()
        .and_then(Path::file_name)
        .is_some_and(|name| name.to_string_lossy().starts_with(PREFIX))
}

/// The process id in a replay worktree's lock reason.
fn pid(reason: &str) -> Option<u32> {
    reason
        .strip_prefix("cigen replay (pid ")?
        .strip_suffix(')')?
        .parse()
        .ok()
}

/// Whether a process with this id is running (`kill -0`).
fn running(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Unregisters a replay worktree (twice forced, since it's locked) and deletes its temporary
/// directory.
fn remove(repo: &Path, path: &Path) {
    let _ = git(
        repo,
        &[
            "worktree".into(),
            "remove".into(),
            "--force".into(),
            "--force".into(),
            path.display().to_string(),
        ],
    );
    if let Some(dir) = path.parent().filter(|_| is_replay_worktree(path)) {
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::{is_replay_worktree, lock_reason, pid};
    use std::path::Path;

    #[test]
    fn a_lock_reason_names_the_replay_process() {
        assert_eq!(pid(&lock_reason(4321)), Some(4321));
        assert_eq!(pid("someone else's lock"), None);
    }

    #[test]
    fn only_worktrees_in_a_replay_directory_are_replay_worktrees() {
        assert!(is_replay_worktree(Path::new(
            "/tmp/cigen-replay-abc123/tree"
        )));
        assert!(!is_replay_worktree(Path::new("/home/me/code/project")));
    }
}
