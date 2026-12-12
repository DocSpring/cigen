//! A job's hash reads the files on disk, which the checkout put there. On GitHub Actions the
//! hash stands for `$GITHUB_SHA`, so a checkout that left another commit, or tracked files that
//! differ from it, would make the hash speak for a tree that isn't the one under test, and a
//! pass of that other tree could skip this commit (#32). That holds for `actions/checkout` at
//! any ref, and for an action that replaces it.
//!
//! Before it hashes, cigen checks that `HEAD` is `$GITHUB_SHA`, that no tracked file is
//! changed or missing, and that git isn't told to stop looking at one (`--assume-unchanged`, or
//! `--skip-worktree` on a file still on disk, which hide an edit from `git status`; a
//! skip-worktree file a sparse checkout left off the disk is fine). When either fails, the hash takes a value used once, so the job runs
//! with a warning saying why. Untracked files don't count: cigen's own caches and the tools a
//! job installs land in the workspace, and a file the checkout added only changes the hash.
//! Its git runs as hashing's does (`crate::git::command`): it trusts a checkout another user
//! owns, as in a container job, and ignores an inherited `GIT_DIR` or `GIT_WORK_TREE`, which
//! would make it check another checkout than the one hashing reads.
//!
//! A limit: a submodule whose `.gitmodules` entry sets `ignore = all` isn't checked. Hashing
//! reads a submodule's pin from the index, never its files, and a job whose checkout brings in
//! submodules hashes every pin (`checkout_options::checks_out_submodules`).
//!
//! Off GitHub Actions (`cigen hash` and `cigen explain` on a laptop, CircleCI) nothing is
//! checked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

/// Turns the check on for this process: `cigen hash` and `cigen plan` do, as the commands CI
/// runs. Library callers (`cigen explain`, replay, tests) hash without it.
pub fn enable() {
    ON.store(true, Ordering::Relaxed);
}

/// Why the working tree under `base_dir` isn't `$GITHUB_SHA`'s, on GitHub Actions with the
/// check on; `None` when it is, or off GitHub Actions. Checked once per directory.
pub fn problem(base_dir: &Path) -> Option<String> {
    static CHECKED: Mutex<BTreeMap<PathBuf, Option<String>>> = Mutex::new(BTreeMap::new());
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let mut checked = CHECKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    checked
        .entry(base_dir.to_path_buf())
        .or_insert_with(|| problem_with(base_dir, |name| std::env::var(name).ok()))
        .clone()
}

/// Whether the index under `base_dir` can stand for its worktree, so hashing may read object IDs
/// from it without reading a file (`hashing::files::objects`): on GitHub Actions with the check
/// on, and the check passed. `git status` there compared the worktree with the index (refreshing
/// stat-dirty entries by content) and the index with HEAD, no entry is assume-unchanged, and every
/// skip-worktree entry is absent from the disk. It ran with git's default stat checks, whatever the repository's config says
/// (`core.trustctime`, `core.checkStat`, `core.fsmonitor`).
pub fn trusted(base_dir: &Path) -> bool {
    ON.load(Ordering::Relaxed)
        && std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true")
        && problem(base_dir).is_none()
}

/// [`problem`], reading the environment through `env`.
pub fn problem_with(base_dir: &Path, env: impl Fn(&str) -> Option<String>) -> Option<String> {
    if env("GITHUB_ACTIONS").as_deref() != Some("true") {
        return None;
    }
    let Some(expected) = env("GITHUB_SHA").filter(|sha| !sha.is_empty()) else {
        return Some("the checkout can't be checked: `GITHUB_SHA` isn't set".to_string());
    };
    let head = match git(base_dir, &["rev-parse", "HEAD"]) {
        Ok(head) => head.trim().to_string(),
        Err(error) => return Some(format!("the checkout can't be checked: {error}")),
    };
    if !head.eq_ignore_ascii_case(&expected) {
        return Some(format!(
            "the checkout left commit {head}, not {expected} (`GITHUB_SHA`), so the hash \
             wouldn't stand for the commit under test"
        ));
    }
    match git(base_dir, &["ls-files", "-v", "-z"]) {
        // `ls-files -v` tags an assume-unchanged file in lower case and a skip-worktree one `S`.
        // A skip-worktree file a sparse checkout left off the disk is fine: nothing on disk can
        // differ from it, and planning reads it from git (`crate::tree`). One on disk isn't: a
        // step could have edited it, and `git status` doesn't look.
        Ok(listed) => {
            if let Some(hidden) = listed.split('\0').find(|line| {
                line.starts_with(|tag: char| tag.is_ascii_lowercase())
                    || line
                        .strip_prefix("S ")
                        .is_some_and(|path| base_dir.join(path).symlink_metadata().is_ok())
            }) {
                return Some(format!(
                    "git is told not to look at a tracked file (`{hidden}`), so a change to it \
                     wouldn't show, and the hash wouldn't stand for the commit under test"
                ));
            }
        }
        Err(error) => return Some(format!("the checkout can't be checked: {error}")),
    }
    // Status decides by stat data first. A repository's config can weaken that check
    // (`core.trustctime=false`, `core.checkStat=minimal`) or hand it to a daemon
    // (`core.fsmonitor`), and then a same-size edit with its mtime put back looks clean while
    // the index keeps the old object ID, which hashing reads. Check with git's defaults.
    let status = [
        "-c",
        "core.trustctime=true",
        "-c",
        "core.checkStat=default",
        "-c",
        "core.fsmonitor=false",
        "--no-optional-locks",
        "status",
        "--porcelain",
        "--untracked-files=no",
    ];
    match git(base_dir, &status) {
        Ok(changed) if changed.is_empty() => None,
        Ok(changed) => {
            let count = changed.lines().count();
            let first = changed.lines().next().unwrap_or_default();
            Some(format!(
                "{count} tracked file(s) differ from commit {expected} after the checkout \
                 (first: `{first}`), so the hash wouldn't stand for the commit under test"
            ))
        }
        Err(error) => Some(format!("the checkout can't be checked: {error}")),
    }
}

/// `git <args>` in `dir`, run as hashing runs git, its output, or why it failed.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = crate::git::command(dir)
        .args(args)
        .output()
        .map_err(|error| format!("`git {}` didn't run: {error}", args.join(" ")))?;
    if !output.status.success() {
        return Err(format!(
            "`git {}` failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests;
