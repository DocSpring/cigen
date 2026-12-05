//! How a job's `checkout:` options decide whether the planner can plan it. The planner hashes
//! the files its own checkout puts in the workspace, at the commit the workflow runs for, so it
//! can stand in for a job only when the job's checkout gives the same files at that commit and
//! the job reads nothing else the checkout brings.
//!
//! - Options that never change the files (`persist-credentials`, `token`, `ssh-*`, …), and the
//!   defaults spelled out (a positive `fetch-depth`, `fetch-tags: false`, `clean: true`), don't
//!   matter: the hash reads the working tree, which they don't touch.
//! - `lfs` and `filter` change what the files hold. They're fine when every
//!   planned job sets the same literal values: the planner then checks out with them too. When
//!   planned jobs disagree, only the jobs that set none are planned, and the planner checks out
//!   the default way. A value from an expression leaves the job out: the planner may not have
//!   what it reads (a job's `env`, a reusable workflow's `inputs`).
//! - Everything else leaves the job out, whatever the other jobs do:
//!   - `path`, `repository` and `github-server-url` put another tree, or the tree elsewhere,
//!     under the job;
//!   - `ref` checks out another commit, so the planner would hash that commit's files while the
//!     job runs this commit's workflow: a change to the job could skip on the ref's old pass;
//!   - `sparse-checkout` leaves files out, and on the planner it would leave out `.cigen/`;
//!   - `submodules` brings in submodules' files, which the hash doesn't read, so a commit that
//!     only moves a submodule's pin would skip;
//!   - `fetch-depth: 0` (or any value but a positive number) and `fetch-tags: true` bring history
//!     and tags, which a job may read (`git describe`, release notes) and no input covers;
//!   - `clean: false` leaves an earlier run's files in the workspace of a self-hosted runner;
//!   - an option cigen doesn't know might do any of these.
//!
//! The options that keep a job's own hash from standing for this commit (`ref`, `path`,
//! `sparse-checkout`, `submodules`, …) are `cigen::checkout_options`'s, shared with the skip flow,
//! and an `actions/checkout` step in the job's steps counts as its `checkout:` does.

use crate::checkout_options::{TreeChange, is_checkout, tree_change};
use crate::plugin::protocol::{JobDefinition, step};
use serde_yaml::Value;
use std::collections::BTreeMap;

/// Inputs that change what the files hold, which the planner can share when every planned job
/// sets the same literal values.
const SHAREABLE: &[&str] = &["lfs", "filter"];

/// The reason for a job whose checkout puts another tree, or the tree elsewhere, in its workspace.
pub const ELSEWHERE: &str = TreeChange::Elsewhere.reason();

/// The reason for a job whose checkout sets `ref`.
pub const OTHER_REF: &str = TreeChange::OtherRef.reason();

/// The reason for a job whose checkout brings in submodules.
pub const SUBMODULES: &str = TreeChange::Submodules.reason();

/// The reason for a job whose checkout is sparse.
pub const SPARSE: &str = TreeChange::Sparse.reason();

/// The reason for a job whose checkout brings history or tags.
pub const HISTORY: &str = "its checkout fetches history or tags (`fetch-depth` other than a positive number, or `fetch-tags: true`), which the job may read and no input covers";

/// The reason for a job whose checkout keeps an earlier run's files.
pub const NOT_CLEAN: &str =
    "its checkout sets `clean: false`, so an earlier run's files may be in its workspace";

/// The reason for a job that sets an option that may change its files from an expression.
pub const EXPRESSION: &str = TreeChange::Expression.reason();

/// The reason for a job with a checkout option cigen doesn't know.
pub const UNKNOWN: &str = TreeChange::Unknown.reason();

/// The reason for a job whose file-changing checkout options differ from other planned jobs'.
pub const DISAGREES: &str = "its checkout options (`lfs` or `filter`) change the files it checks out, and other planned jobs check out differently";

/// An option's value: the YAML the converter serialized it to.
fn value(text: &str) -> Value {
    serde_yaml::from_str(text).unwrap_or_else(|_| Value::String(text.to_string()))
}

fn values(job: &JobDefinition) -> BTreeMap<&str, Value> {
    job.checkout
        .iter()
        .map(|(key, text)| (key.as_str(), value(text)))
        .collect()
}

/// Why `job`'s checkout keeps its own hash from reading this commit's files, if it does: its
/// `checkout:` options, or an `actions/checkout` step in its steps. Such a job has no skip flow
/// either (`cigen::skip_flow`), and this is the reason the plan gives.
pub(crate) fn tree_reason(job: &JobDefinition) -> Option<&'static str> {
    let values = values(job);
    let settings = tree_change(values.iter().map(|(key, value)| (*key, value)));
    let steps = || {
        job.steps.iter().find_map(|step| match &step.step_type {
            Some(step::StepType::Uses(uses)) if is_checkout(&uses.module) => {
                let with: BTreeMap<&str, Value> = uses
                    .with
                    .iter()
                    .map(|(key, text)| (key.as_str(), value(text)))
                    .collect();
                tree_change(with.iter().map(|(key, value)| (*key, value)))
            }
            _ => None,
        })
    };
    settings.or_else(steps).map(TreeChange::reason)
}

/// Why `job`'s checkout keeps it out of the plan whatever the other jobs do, if it does.
pub(super) fn own_reason(job: &JobDefinition) -> Option<&'static str> {
    if let Some(reason) = tree_reason(job) {
        return Some(reason);
    }
    let values = values(job);
    let get = |key: &str| values.get(key);
    let shallow = get("fetch-depth").is_none_or(|depth| depth.as_u64().is_some_and(|n| n > 0));
    let no_tags = get("fetch-tags").is_none_or(|tags| *tags == Value::Bool(false));
    if !shallow || !no_tags {
        return Some(HISTORY);
    }
    if get("clean").is_some_and(|clean| *clean != Value::Bool(true)) {
        return Some(NOT_CLEAN);
    }
    None
}

/// A job's file-changing checkout options, the ones the planner must check out with too.
fn shareable(job: &JobDefinition) -> BTreeMap<String, String> {
    job.checkout
        .iter()
        .filter(|(key, _)| SHAREABLE.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The planner's checkout options for `candidates` (the jobs it would plan but for their
/// checkouts), and the candidates it leaves out after all: the shared options when every
/// candidate sets the same ones; otherwise none, leaving out every candidate that sets any.
pub(super) fn shared<'a>(
    candidates: &[&'a JobDefinition],
) -> (BTreeMap<String, String>, Vec<&'a str>) {
    let options: Vec<BTreeMap<String, String>> =
        candidates.iter().map(|job| shareable(job)).collect();
    match options.first() {
        Some(first) if options.iter().all(|other| other == first) => (first.clone(), Vec::new()),
        _ => (
            BTreeMap::new(),
            candidates
                .iter()
                .zip(&options)
                .filter(|(_, options)| !options.is_empty())
                .map(|(job, _)| job.id.as_str())
                .collect(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(options: &[(&str, &str)]) -> JobDefinition {
        JobDefinition {
            checkout: options
                .iter()
                .map(|(key, value)| (key.to_string(), value.to_string()))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn each_option_that_changes_the_commit_files_or_history_has_its_reason() {
        type Options<'a> = &'a [(&'a str, &'a str)];
        let cases: &[(Options, Option<&str>)] = &[
            (&[], None),
            (&[("persist-credentials", "false")], None),
            (&[("token", "${{ secrets.TOKEN }}")], None),
            (&[("fetch-depth", "1")], None),
            (&[("fetch-depth", "50")], None),
            (&[("fetch-tags", "false")], None),
            (&[("clean", "true")], None),
            (&[("lfs", "true")], None),
            (&[("submodules", "false")], None),
            (&[("submodules", "recursive")], Some(SUBMODULES)),
            (&[("filter", "blob:none")], None),
            (&[("path", "app")], Some(ELSEWHERE)),
            (&[("repository", "a/b")], Some(ELSEWHERE)),
            (
                &[("github-server-url", "https://git.example")],
                Some(ELSEWHERE),
            ),
            (&[("ref", "main")], Some(OTHER_REF)),
            (&[("ref", "${{ inputs.ref }}")], Some(OTHER_REF)),
            (&[("sparse-checkout", "src")], Some(SPARSE)),
            (&[("sparse-checkout-cone-mode", "false")], Some(SPARSE)),
            (&[("fetch-depth", "0")], Some(HISTORY)),
            (&[("fetch-depth", "'1'")], Some(HISTORY)),
            (&[("fetch-depth", "${{ env.DEPTH }}")], Some(HISTORY)),
            (&[("fetch-tags", "true")], Some(HISTORY)),
            (&[("clean", "false")], Some(NOT_CLEAN)),
            (&[("lfs", "${{ env.LFS }}")], Some(EXPRESSION)),
            (
                &[("submodules", "${{ inputs.submodules }}")],
                Some(EXPRESSION),
            ),
            (&[("new-option", "x")], Some(UNKNOWN)),
        ];
        for (options, expected) in cases {
            assert_eq!(own_reason(&job(options)), *expected, "{options:?}");
        }
    }
}
