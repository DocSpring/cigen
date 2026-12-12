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
//! - `submodules` (anything but `false`) isn't among them: it brings in the submodules' files,
//!   which each submodule's pin fixes, and such a job's hash reads every pin
//!   ([`checks_out_submodules`], `inputs::derive`).
//! - An option cigen doesn't know might do any of these.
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
    /// An option cigen doesn't know.
    Unknown,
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
            Self::Unknown => {
                "its checkout has an option cigen doesn't know, which might change the files it checks out"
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

/// Options that change what the files hold, and that cigen reads here: `submodules` (below),
/// and `lfs` and `filter`, which the hash covers as the working tree has them.
const CONTENT: &[&str] = &["lfs", "submodules", "filter"];

/// Another tree, or the tree somewhere other than the workspace root the hash reads.
const ELSEWHERE: &[&str] = &["path", "repository", "github-server-url"];
/// Only some of this commit's files: a change outside the sparse set never reaches the hash.
const SPARSE: &[&str] = &["sparse-checkout", "sparse-checkout-cone-mode"];

fn known(key: &str) -> bool {
    [
        KEEP_FILES,
        HISTORY_AND_CLEAN,
        ELSEWHERE,
        SPARSE,
        CONTENT,
        &["ref"],
    ]
    .iter()
    .any(|list| list.contains(&key))
}

/// A literal `submodules` value that checks submodules out: `true`, `recursive`, anything but
/// `false`.
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Bool(value) => *value,
        Value::Null => false,
        Value::String(text) => !text.trim().eq_ignore_ascii_case("false"),
        _ => true,
    }
}

/// Whether `uses` is `actions/checkout`, at any version or commit. GitHub resolves an action's
/// owner and repository whatever their case, so `Actions/Checkout@v4` is the same action.
pub fn is_checkout(uses: &str) -> bool {
    crate::action_inputs::is_action(uses, "actions/checkout")
}

/// Why `job`'s hash can't stand for this commit's files: its `checkout:` options, or the
/// inputs of an `actions/checkout` step in its own steps.
pub fn job_tree_change(job: &crate::schema::Job) -> Option<TreeChange> {
    let settings = job
        .checkout
        .as_ref()
        .and_then(|options| tree_change(options.iter().map(|(key, value)| (key.as_str(), value))));
    settings.or_else(|| {
        job.steps.iter().find_map(|step| match step {
            crate::schema::Step::Uses(step) if is_checkout(&step.uses) => {
                tree_change(step.with.iter().map(|(key, value)| (key.as_str(), value)))
            }
            _ => None,
        })
    })
}

/// Whether the checkout `options` bring in submodules: `submodules` set to anything but `false`
/// (`true`, `recursive`), in any case. One set from an expression is a [`TreeChange`].
pub fn submodules<'a>(options: impl IntoIterator<Item = (&'a str, &'a Value)>) -> bool {
    (options.into_iter())
        .any(|(key, value)| key.eq_ignore_ascii_case("submodules") && is_truthy(value))
}

/// Whether `job`'s `checkout:` options bring in submodules.
pub fn job_checks_out_submodules(job: &crate::schema::Job) -> bool {
    (job.checkout.as_ref())
        .is_some_and(|options| submodules(options.iter().map(|(key, value)| (key.as_str(), value))))
}

/// Whether `step` brings in submodules at their pins: an `actions/checkout` step with
/// `submodules`, or a run step with a `git submodule` command (`git submodule update --init`).
/// `--remote` moves past the pins, which the strict reader refuses; one under `trust_inputs` or
/// `strict_inputs: false` still gets the pins hashed.
pub fn checks_out_submodules(step: &crate::schema::Step) -> bool {
    match step {
        crate::schema::Step::Uses(step) if is_checkout(&step.uses) => {
            submodules(step.with.iter().map(|(key, value)| (key.as_str(), value)))
        }
        crate::schema::Step::Run(step) => {
            let words: Vec<&str> = step.run.command().split_whitespace().collect();
            words
                .windows(2)
                .any(|pair| pair[0].ends_with("git") && pair[1] == "submodule")
        }
        _ => false,
    }
}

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
    // GitHub matches a step's `with:` keys to the action's inputs whatever their case (#668).
    let lowered: Vec<(String, &Value)> = (options.into_iter())
        .map(|(key, value)| (key.to_ascii_lowercase(), value))
        .collect();
    let options = lowered.iter().map(|(key, value)| (key.as_str(), *value));
    let has = |keys: &[&str]| options.clone().any(|(key, _)| keys.contains(&key));
    if has(ELSEWHERE) {
        Some(TreeChange::Elsewhere)
    } else if has(&["ref"]) {
        Some(TreeChange::OtherRef)
    } else if has(SPARSE) {
        Some(TreeChange::Sparse)
    // `ref` (above) counts whatever its value. An expression elsewhere counts unless the option
    // is in one of the two lists that can't change this commit's files.
    } else if options.clone().any(|(key, value)| {
        !KEEP_FILES.contains(&key) && !HISTORY_AND_CLEAN.contains(&key) && is_expression(value)
    }) {
        Some(TreeChange::Expression)
    } else if options.clone().any(|(key, _)| !known(key)) {
        Some(TreeChange::Unknown)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkout_is_matched_whatever_its_case_and_version() {
        for uses in [
            "actions/checkout@v4",
            "Actions/Checkout@v4",
            "ACTIONS/CHECKOUT@main",
            "actions/checkout@0123456789abcdef0123456789abcdef01234567",
        ] {
            assert!(is_checkout(uses), "{uses}");
        }
        for uses in [
            "actions/checkout-extra@v1",
            "someone/checkout@v4",
            "actions/cache@v4",
        ] {
            assert!(!is_checkout(uses), "{uses}");
        }
    }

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
        // Submodules are hashed by their pins instead (`submodules`).
        assert_eq!(change("submodules: true"), None);
        assert_eq!(change("Submodules: recursive"), None);
        assert_eq!(
            change("submodules: ${{ env.SUBMODULES }}"),
            Some(TreeChange::Expression)
        );
        assert_eq!(change("new-option: x"), Some(TreeChange::Unknown));
    }

    #[test]
    fn submodules_are_brought_in_by_anything_but_false() {
        let brings = |yaml: &str| {
            let map: serde_yaml::Mapping = serde_yaml::from_str(yaml).unwrap();
            submodules(
                map.iter()
                    .map(|(key, value)| (key.as_str().unwrap(), value)),
            )
        };
        for yaml in [
            "submodules: true",
            "submodules: recursive",
            "SUBMODULES: 'True'",
        ] {
            assert!(brings(yaml), "{yaml}");
        }
        for yaml in [
            "submodules: false",
            "submodules: 'FALSE'",
            "submodules:",
            "lfs: true",
        ] {
            assert!(!brings(yaml), "{yaml}");
        }
    }
}
