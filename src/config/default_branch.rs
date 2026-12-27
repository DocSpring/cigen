//! The `default_branch_unset` warning (#1087): the checkout's `origin/HEAD` names a default branch
//! other than `main`, and `default_branch:` isn't set. cigen then runs the GitHub default trigger
//! on pushes to `main`, and CircleCI pipelines look up `main`'s passes, so the default branch
//! records nothing that others reuse. A checkout often has no `origin/HEAD` (CI's, a fresh
//! `git init`), so this can only warn: generation never reads it.

use crate::schema::CigenConfig;
use std::path::Path;

pub const CODE: &str = "default_branch_unset";

/// One warning when `origin/HEAD` names another branch than `main` and `default_branch:` is unset.
pub fn warnings(config: &CigenConfig, root: &Path) -> Vec<String> {
    if config.default_branch.is_some() {
        return Vec::new();
    }
    let Some(branch) = origin_head(root) else {
        return Vec::new();
    };
    if branch == config.default_branch() {
        return Vec::new();
    }
    vec![format!(
        "`origin/HEAD` names `{branch}` as the default branch, but cigen takes `main` without `default_branch:`: the default branch's passes go unused and the GitHub default trigger runs only on pushes to `main`. Set `default_branch: {branch}` at the top of the config."
    )]
}

/// The branch `refs/remotes/origin/HEAD` points at, if the checkout has one.
fn origin_head(root: &Path) -> Option<String> {
    let output = crate::git::command(root)
        .args([
            "symbolic-ref",
            "--quiet",
            "--short",
            "refs/remotes/origin/HEAD",
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8(output.stdout).ok()?;
    let branch = text.trim().strip_prefix("origin/")?;
    (!branch.is_empty()).then(|| branch.to_string())
}
