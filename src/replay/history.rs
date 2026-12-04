//! The commits to replay, and a temporary worktree to check each one out in. The user's own
//! working tree is never touched.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Which commits to replay.
#[derive(Debug, Clone)]
pub enum Range {
    /// The last N first-parent commits of HEAD.
    Last(usize),
    /// A `<from>..<to>` range, as git understands it.
    Between(String),
}

#[derive(Debug, Clone)]
pub struct Commit {
    pub sha: String,
    /// Committer date, in seconds since the epoch
    pub time: i64,
    /// Committer date, ISO 8601
    pub date: String,
    pub subject: String,
}

/// The first-parent commits of `range`, oldest first.
pub fn commits(repo: &Path, range: &Range) -> Result<Vec<Commit>> {
    let mut args = vec![
        "log".to_string(),
        "--first-parent".to_string(),
        "--reverse".to_string(),
        "--format=%H%x00%ct%x00%cI%x00%s".to_string(),
    ];
    match range {
        Range::Last(count) => {
            args.push(format!("--max-count={count}"));
            args.push("HEAD".to_string());
        }
        Range::Between(spec) => args.push(spec.clone()),
    }
    args.push("--".to_string());
    let output = git(repo, &args)?;
    output
        .lines()
        .filter(|line| !line.is_empty())
        .map(parse_commit)
        .collect()
}

fn parse_commit(line: &str) -> Result<Commit> {
    let mut parts = line.splitn(4, '\0');
    let (Some(sha), Some(time), Some(date), Some(subject)) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        bail!("unexpected `git log` output: {line}");
    };
    Ok(Commit {
        sha: sha.to_string(),
        time: time.parse().with_context(|| {
            format!("commit {sha} has a committer date git didn't print as a number")
        })?,
        date: date.to_string(),
        subject: subject.to_string(),
    })
}

/// A detached worktree of `repo` in a temporary directory, removed when dropped.
pub struct Worktree {
    repo: PathBuf,
    path: PathBuf,
    _dir: TempDir,
}

impl Worktree {
    pub fn new(repo: &Path, sha: &str) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("cigen-replay-")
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
        let path = self.path.display().to_string();
        // Best effort: if this fails, `git worktree prune` cleans up once the directory is gone.
        let _ = git(
            &self.repo,
            &["worktree".into(), "remove".into(), "--force".into(), path],
        );
    }
}

/// Runs git in `cwd` (through `crate::git::command`, so a checkout owned by another user works),
/// ignoring any `GIT_*` variables inherited from a git hook.
fn git(cwd: &Path, args: &[String]) -> Result<String> {
    let mut command = crate::git::command(cwd);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let output = command.args(args).output().context("running git")?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8(output.stdout)?)
}
