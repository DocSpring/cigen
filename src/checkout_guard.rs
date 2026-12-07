//! A job's hash reads the files on disk, which the checkout put there. On GitHub Actions the
//! hash stands for `$GITHUB_SHA`, so a checkout that left another commit, or tracked files that
//! differ from it, would make the hash speak for a tree that isn't the one under test, and a
//! pass of that other tree could skip this commit (#32). That holds for `actions/checkout` at
//! any ref, and for an action that replaces it.
//!
//! Before it hashes, cigen checks that `HEAD` is `$GITHUB_SHA` and that no tracked file is
//! changed or missing. When either fails, the hash takes a value used once, so the job runs
//! with a warning saying why. Untracked files don't count: cigen's own caches and the tools a
//! job installs land in the workspace, and a file the checkout added only changes the hash.
//! Off GitHub Actions (`cigen hash` and `cigen explain` on a laptop, CircleCI) nothing is
//! checked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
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

/// [`problem`], reading the environment through `env`.
pub fn problem_with(base_dir: &Path, env: impl Fn(&str) -> Option<String>) -> Option<String> {
    if env("GITHUB_ACTIONS").as_deref() != Some("true") {
        return None;
    }
    let Some(expected) = env("GITHUB_SHA").filter(|sha| !sha.is_empty()) else {
        return Some("the checkout can't be checked: `GITHUB_SHA` isn't set".to_string());
    };
    let head = match git(base_dir, &["rev-parse", "HEAD"]) {
        Ok(head) => head,
        Err(error) => return Some(format!("the checkout can't be checked: {error}")),
    };
    if !head.eq_ignore_ascii_case(&expected) {
        return Some(format!(
            "the checkout left commit {head}, not {expected} (`GITHUB_SHA`), so the hash \
             wouldn't stand for the commit under test"
        ));
    }
    match git(base_dir, &["status", "--porcelain", "--untracked-files=no"]) {
        Ok(changed) if changed.is_empty() => None,
        Ok(changed) => {
            let count = changed.lines().count();
            let first = changed.lines().next().unwrap_or_default().trim();
            Some(format!(
                "{count} tracked file(s) differ from commit {expected} after the checkout \
                 (first: `{first}`), so the hash wouldn't stand for the commit under test"
            ))
        }
        Err(error) => Some(format!("the checkout can't be checked: {error}")),
    }
}

/// `git <args>` in `dir`, its trimmed output, or why it failed.
fn git(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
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
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests;
