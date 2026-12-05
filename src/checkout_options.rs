//! The `checkout:` options after which a job's own hash can't stand for the commit it runs for,
//! so the job gets no skip flow (`cigen::skip_flow`) and the planner leaves it out
//! (`planning::checkout`). One list, so the two modes can't drift apart.
//!
//! - `path`, `repository` and `github-server-url` put another tree, or the tree elsewhere, under
//!   the job: the hash, at the workspace root, wouldn't read what the job runs.
//! - `ref` checks out another commit: the hash would read that commit's files while the job
//!   runs this commit's workflow, so a change to the job could skip on the ref's old pass.
//! - `sparse-checkout` leaves files out: a change outside the sparse set (`.cigen/` among them)
//!   wouldn't reach the hash.
//! - An option set from an expression may do any of these, and cigen can't evaluate it the way
//!   the job does. Options that never change the files ([`KEEP_FILES`]: credentials, progress)
//!   and the history and cleaning options ([`HISTORY_AND_CLEAN`], which the planner judges on
//!   its own) are exempt, so `token: ${{ secrets.TOKEN }}` keeps a job's skip.

use serde_yaml::Value;
use std::fmt;

/// Why a job's checkout keeps its hash from reading this commit's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TreeChange {
    /// `path`, `repository` or `github-server-url`.
    Elsewhere,
    /// `ref`.
    OtherRef,
    /// `sparse-checkout` or `sparse-checkout-cone-mode`.
    Sparse,
    /// Any option set from an expression.
    Expression,
}

impl TreeChange {
    /// Why such a job always runs, as `cigen plan` and the generate warnings say it.
    pub const fn reason(self) -> &'static str {
        match self {
            Self::Elsewhere => {
                "its checkout sets `path`, `repository` or `github-server-url`, so its hash wouldn't read what it checks out"
            }
            Self::OtherRef => {
                "its checkout sets `ref`, so it may check out another commit than the one it runs for"
            }
            Self::Sparse => {
                "its checkout sets `sparse-checkout`, which leaves out files its hash must read"
            }
            Self::Expression => {
                "its checkout sets an option from an expression, which cigen can't evaluate the way the job does"
            }
        }
    }
}

impl fmt::Display for TreeChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.reason())
    }
}

/// `actions/checkout` inputs that leave the checked-out files as they are, whatever their value:
/// credentials and logging, so an expression in one (`token: ${{ secrets.TOKEN }}`) is fine.
pub const KEEP_FILES: &[&str] = &[
    "persist-credentials",
    "show-progress",
    "set-safe-directory",
    "token",
    "ssh-key",
    "ssh-known-hosts",
    "ssh-strict",
    "ssh-user",
];

/// Inputs that bring history or tags, or keep an earlier run's files: this commit's files are
/// the same either way, so the job's own hash is right and only the planner, which stands in for
/// the job, minds them (`planning::checkout`), expression or not.
pub const HISTORY_AND_CLEAN: &[&str] = &["fetch-depth", "fetch-tags", "clean"];

/// Another tree, or the tree somewhere other than the workspace root the hash reads.
const ELSEWHERE: &[&str] = &["path", "repository", "github-server-url"];
/// Only some of this commit's files: a change outside the sparse set never reaches the hash.
const SPARSE: &[&str] = &["sparse-checkout", "sparse-checkout-cone-mode"];

/// Whether `value` is, or holds, a GitHub expression.
pub fn is_expression(value: &Value) -> bool {
    match value {
        Value::String(text) => text.contains("${{"),
        Value::Sequence(items) => items.iter().any(is_expression),
        Value::Mapping(map) => map.values().any(is_expression),
        Value::Tagged(tagged) => is_expression(&tagged.value),
        _ => false,
    }
}

/// Why the checkout `options` keep a job's hash from reading this commit's files, if they do.
pub fn tree_change<'a>(
    options: impl IntoIterator<Item = (&'a str, &'a Value)> + Clone,
) -> Option<TreeChange> {
    let has = |keys: &[&str]| {
        options
            .clone()
            .into_iter()
            .any(|(key, _)| keys.contains(&key))
    };
    if has(ELSEWHERE) {
        Some(TreeChange::Elsewhere)
    } else if has(&["ref"]) {
        Some(TreeChange::OtherRef)
    } else if has(SPARSE) {
        Some(TreeChange::Sparse)
    // `ref` (above) is matched whatever its value. An expression elsewhere counts unless the
    // option is one of the two lists that can't change this commit's files: `lfs`, `submodules`,
    // `filter`, and options cigen doesn't know, may.
    } else if options.into_iter().any(|(key, value)| {
        !KEEP_FILES.contains(&key) && !HISTORY_AND_CLEAN.contains(&key) && is_expression(value)
    }) {
        Some(TreeChange::Expression)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn change(yaml: &str) -> Option<TreeChange> {
        let options: std::collections::BTreeMap<String, Value> =
            serde_yaml::from_str(yaml).unwrap();
        tree_change(options.iter().map(|(key, value)| (key.as_str(), value)))
    }

    #[test]
    fn each_option_that_moves_the_tree_has_its_change() {
        assert_eq!(change("path: sub"), Some(TreeChange::Elsewhere));
        assert_eq!(change("repository: o/r"), Some(TreeChange::Elsewhere));
        assert_eq!(
            change("github-server-url: https://x"),
            Some(TreeChange::Elsewhere)
        );
        assert_eq!(change("ref: stable"), Some(TreeChange::OtherRef));
        assert_eq!(change("sparse-checkout: src"), Some(TreeChange::Sparse));
        assert_eq!(
            change("sparse-checkout-cone-mode: false"),
            Some(TreeChange::Sparse)
        );
        assert_eq!(
            change("lfs: ${{ inputs.lfs }}"),
            Some(TreeChange::Expression)
        );
        assert_eq!(
            change("new-option: ${{ env.X }}"),
            Some(TreeChange::Expression)
        );
        assert_eq!(
            change("token: ${{ secrets.TOKEN }}\nfetch-depth: ${{ env.DEPTH }}"),
            None
        );
        assert_eq!(change("fetch-depth: 0\nfetch-tags: true\nlfs: true"), None);
    }
}
