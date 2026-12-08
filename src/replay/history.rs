//! The commits to replay, and the git command every replay step runs.

use anyhow::{Context, Result, bail};
use std::path::Path;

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

/// The branch the range replays, when git can name it: HEAD's for `--last`, the end of
/// `<from>..<to>` when that's a local or remote branch.
pub fn branch(repo: &Path, range: &Range) -> Option<String> {
    let head = || {
        git(
            repo,
            &[
                "symbolic-ref".into(),
                "--quiet".into(),
                "--short".into(),
                "HEAD".into(),
            ],
        )
        .ok()
        .map(|name| name.trim().to_string())
    };
    let to = match range {
        Range::Last(_) => return head(),
        Range::Between(spec) => spec.rsplit("..").next().unwrap_or_default(),
    };
    if to.is_empty() || to == "HEAD" {
        return head();
    }
    let exists = |reference: String| {
        git(
            repo,
            &[
                "show-ref".into(),
                "--verify".into(),
                "--quiet".into(),
                reference,
            ],
        )
        .is_ok()
    };
    if exists(format!("refs/heads/{to}")) {
        Some(to.to_string())
    } else if exists(format!("refs/remotes/{to}")) {
        to.split_once('/').map(|(_, name)| name.to_string())
    } else {
        None
    }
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

/// Runs git in `cwd` through `crate::git::command` (so a checkout owned by another user works),
/// with every inherited `GIT_*` variable cleared, the repository's hooks turned off, and Git LFS
/// leaving pointer files as they are: replay checks out every commit, and only needs the files'
/// bytes as committed.
pub(super) fn git(cwd: &Path, args: &[String]) -> Result<String> {
    let mut command = crate::git::command(cwd);
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    // Checking an old commit out in a partial clone fetches the blobs it lacks; that's replay's
    // own doing, unlike a planning read.
    command.env_remove(crate::git::NO_LAZY_FETCH);
    command
        .env("GIT_LFS_SKIP_SMUDGE", "1")
        .args(["-c", "core.hooksPath=/dev/null"]);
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
