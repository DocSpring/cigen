//! `local_clone:`: on a self-hosted runner, a step before cigen's checkout updates a bare mirror
//! of the repository on the runner and points the workspace's `.git` at the mirror's objects
//! (`objects/info/alternates`), so `actions/checkout` fetches only what the mirror lacks. A step
//! after it fails the job unless the checkout is exactly the run's commit, with a clean tree.
//!
//! Prepare can only make a job slower or faster: `continue-on-error`, and every problem (no
//! `flock`, a lock held past the timeout, a failed fetch) leaves the checkout to fetch everything
//! itself. A mirror that lies can't pass a job either: git trusts stored objects without
//! re-hashing them, so when the workspace borrows objects, Verify re-hashes the commit and every
//! file and rebuilds the tree they make (about 3 s for the Linux kernel's 97,000 files on 12
//! cores). The scripts are written once, in the workflow's `env:`, never from the checkout,
//! which is what Verify checks. The setting isn't in any hash: the commit checked out is the same.

use cigen::plugin::protocol::{Diagnostic, JobDefinition, diagnostic};
use serde_yaml::{Mapping, Value};

/// The workflow-level variables that hold the scripts.
pub(crate) const PREPARE_VARIABLE: &str = "CIGEN_LOCAL_CLONE_PREPARE";
pub(crate) const VERIFY_VARIABLE: &str = "CIGEN_LOCAL_CLONE_VERIFY";

const PREPARE_RUN: &str = "eval \"$CIGEN_LOCAL_CLONE_PREPARE\"";
const VERIFY_RUN: &str = "eval \"$CIGEN_LOCAL_CLONE_VERIFY\"";

/// Where Prepare runs: a self-hosted Linux runner, for a run whose code is trusted.
/// `pull_request_target`, and any event about a pull request from a fork (`pull_request`,
/// `pull_request_review`, …), run code as the user that owns the mirror.
const PREPARE_CONDITION: &str = "runner.environment == 'self-hosted' && runner.os == 'Linux' && \
     github.event_name != 'pull_request_target' && (github.event.pull_request == null || \
     github.event.pull_request.head.repo.full_name == github.repository)";

/// Where Verify runs: every self-hosted Linux run, since a workspace keeps the link to the mirror
/// from an earlier job whatever this run's event. Prepare links a workspace only on Linux.
const VERIFY_CONDITION: &str = "runner.environment == 'self-hosted' && runner.os == 'Linux'";

/// The scripts, shared with the CircleCI provider (`cigen::local_clone_scripts`).
pub(crate) const PREPARE: &str = cigen::local_clone_scripts::GITHUB_PREPARE;
pub(crate) const VERIFY: &str = cigen::local_clone_scripts::GITHUB_VERIFY;

/// The env both steps share: the checkout's `path`, and the commit it must end at.
/// The variables both steps read. `CIGEN_LOCAL_CLONE_SPARSE` says the job's checkout is sparse,
/// so skip-worktree entries are expected: never git's own `core.sparseCheckout`, which an earlier
/// job can leave behind in a workspace to hide a file.
fn shared_env(job: &JobDefinition) -> Mapping {
    let mut env = Mapping::new();
    if let Some(path) = job.checkout.get("path") {
        env.insert("CIGEN_LOCAL_CLONE_PATH".into(), path.clone().into());
    }
    if job.checkout.contains_key("sparse-checkout") {
        env.insert("CIGEN_LOCAL_CLONE_SPARSE".into(), "true".into());
    }
    env.insert("CIGEN_LOCAL_CLONE_SHA".into(), "${{ github.sha }}".into());
    env
}

fn applies(job: &JobDefinition, job_map: &Mapping) -> bool {
    job.local_clone.is_some() && !job_map.contains_key("container")
}

/// The job's Prepare step, before the checkout, or None.
pub(super) fn prepare_step(job: &JobDefinition, job_map: &Mapping) -> Option<Mapping> {
    if !applies(job, job_map) {
        return None;
    }
    let clone = job.local_clone.as_ref()?;
    let mut env = Mapping::new();
    env.insert("CIGEN_LOCAL_CLONE".into(), clone.path.clone().into());
    env.insert(
        "CIGEN_LOCAL_CLONE_TIMEOUT".into(),
        clone.timeout.to_string().into(),
    );
    env.insert(
        "CIGEN_LOCAL_CLONE_TOKEN".into(),
        "${{ github.token }}".into(),
    );
    env.extend(shared_env(job));
    let mut step = Mapping::new();
    step.insert("name".into(), "Prepare local clone".into());
    step.insert("if".into(), PREPARE_CONDITION.into());
    step.insert("continue-on-error".into(), true.into());
    step.insert("shell".into(), "bash".into());
    step.insert("run".into(), PREPARE_RUN.into());
    step.insert("env".into(), Value::Mapping(env));
    Some(step)
}

/// The job's Verify step, right after the checkout, or None.
pub(super) fn verify_step(job: &JobDefinition, job_map: &Mapping) -> Option<Mapping> {
    if !applies(job, job_map) {
        return None;
    }
    let mut step = Mapping::new();
    step.insert("name".into(), "Verify checkout".into());
    step.insert("if".into(), VERIFY_CONDITION.into());
    step.insert("shell".into(), "bash".into());
    step.insert("run".into(), VERIFY_RUN.into());
    step.insert("env".into(), Value::Mapping(shared_env(job)));
    Some(step)
}

/// Whether a job's steps run the scripts, so the workflow's `env:` needs them.
pub(crate) fn runs_scripts(steps: &[Value]) -> bool {
    steps
        .iter()
        .any(|step| step.get("run").and_then(Value::as_str) == Some(PREPARE_RUN))
}

/// A warning for each job whose `local_clone` can't apply: a `container:` job, whose steps don't
/// see the runner's folders, or one on a GitHub-hosted runner, which keeps nothing between jobs.
pub(crate) fn warnings(
    workflow: &str,
    jobs: &[JobDefinition],
    rendered: &Mapping,
) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for job in jobs.iter().filter(|job| job.local_clone.is_some()) {
        let Some(job_map) = rendered.get(job.id.as_str()).and_then(Value::as_mapping) else {
            continue;
        };
        let reason = if job_map.contains_key("container") {
            "it runs in a `container:`, whose steps don't see the runner's folders"
        } else if job_map
            .get("runs-on")
            .and_then(Value::as_str)
            .is_some_and(|label| {
                ["ubuntu-", "windows-", "macos-"]
                    .iter()
                    .any(|p| label.starts_with(p))
            })
        {
            "it runs on a GitHub-hosted runner, which keeps nothing between jobs"
        } else {
            continue;
        };
        out.push(Diagnostic {
            level: diagnostic::Level::Warning as i32,
            code: "local_clone_unused".to_string(),
            title: format!("`{}` gets no local clone in workflow '{workflow}'", job.id),
            message: format!("job `{}` sets `local_clone`, but {reason}", job.id),
            fix_hint: "set `local_clone: false` on the job, or run it on a self-hosted runner"
                .to_string(),
            loc: None,
        });
    }
    out
}
