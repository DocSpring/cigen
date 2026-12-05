//! How a job's `checkout:` options decide whether the planner can plan it. The planner hashes
//! the files its own checkout puts in the workspace, so it can stand in for a job only when the
//! two checkouts give the same files.
//!
//! - Options that never change the files (`fetch-depth`, `persist-credentials`, `clean`, …) don't
//!   matter: the hash reads the working tree, which they don't touch.
//! - Options that change which files there are or what they hold (`ref`, `lfs`, `submodules`,
//!   `sparse-checkout`, `filter`) are fine when every planned job sets the same ones: the planner
//!   then checks out with them too. When planned jobs disagree, only the jobs that set none are
//!   planned, and the planner checks out the default way.
//! - `path` and `repository` put another tree, or the tree elsewhere, under the job: such a job
//!   is never planned. So is a job with an option cigen doesn't know, which might change files.

use crate::plugin::protocol::JobDefinition;
use std::collections::BTreeMap;

/// `actions/checkout` inputs that leave the checked-out files as they are.
const KEEP_FILES: &[&str] = &[
    "fetch-depth",
    "fetch-tags",
    "persist-credentials",
    "clean",
    "show-progress",
    "set-safe-directory",
    "token",
    "ssh-key",
    "ssh-known-hosts",
    "ssh-strict",
    "ssh-user",
    "github-server-url",
];

/// Inputs that change the files, which the planner can share when every planned job agrees.
const SHAREABLE: &[&str] = &[
    "ref",
    "lfs",
    "submodules",
    "sparse-checkout",
    "sparse-checkout-cone-mode",
    "filter",
];

/// The reason for a job whose checkout puts another tree, or the tree elsewhere, in its workspace.
pub const ELSEWHERE: &str =
    "its checkout sets `path` or `repository`, so the planner can't hash what it checks out";

/// The reason for a job with a checkout option cigen doesn't know.
pub const UNKNOWN: &str =
    "its checkout has an option cigen doesn't know, which might change the files it checks out";

/// The reason for a job whose file-changing checkout options differ from other planned jobs'.
pub const DISAGREES: &str = "its checkout options (`ref`, `lfs`, `submodules`, `sparse-checkout` or `filter`) change the files it checks out, and other planned jobs check out differently";

/// Why `job`'s checkout keeps it out of the plan whatever the other jobs do, if it does.
pub(super) fn own_reason(job: &JobDefinition) -> Option<&'static str> {
    let keys = || job.checkout.keys().map(String::as_str);
    if keys().any(|key| key == "path" || key == "repository") {
        Some(ELSEWHERE)
    } else if keys().any(|key| !KEEP_FILES.contains(&key) && !SHAREABLE.contains(&key)) {
        Some(UNKNOWN)
    } else {
        None
    }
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
