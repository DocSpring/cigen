//! A warning for a shape the GitHub Actions cache store can't defend: a workflow on a trigger
//! outside [`RECORDING_EVENTS`] (`pull_request_target`, `issue_comment`, `workflow_run`, …) that
//! checks out a pull request's code. Its runs are in the default branch's cache scope, which
//! every run trusts, and code running there can save to that scope directly (cache poisoning),
//! whatever cigen's own save steps do. The HTTP store's server checks the run's event itself, so
//! only jobs whose passes live in the cache are at risk: every skipping job outside a `skip:
//! planner` workflow, and every one inside it without a `pass_store` (a matrix job checks its own
//! pass in the job, so it counts too). cigen sees only its own workflows.

use crate::github_events::RECORDING_EVENTS;
use crate::schema::{CigenConfig, Job, SkipMode, Step};
use serde_yaml::Value;

/// One warning per job that checks out a pull request's code in a workflow whose triggers include
/// one outside [`RECORDING_EVENTS`], when the passes live in the GitHub Actions cache.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    if !config.providers.iter().any(|p| p == "github") {
        return Vec::new();
    }
    let Some(cached) = config
        .jobs
        .iter()
        .find(|(_, job)| keeps_passes_in_the_cache(config, job))
        .map(|(id, _)| id)
    else {
        return Vec::new();
    };
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        let untrusted = untrusted_triggers(config, workflow);
        let Some(reference) = pull_request_checkout(job) else {
            continue;
        };
        if untrusted.is_empty() {
            continue;
        }
        warnings.push(format!(
            "workflow `{workflow}` runs on {} and its job `{id}` checks out the pull request's code \
             (`ref: {reference}`). Those runs are in the default branch's GitHub Actions cache scope, \
             which every run trusts, and code they run can save a pass there that `main` would skip \
             on (job `{cached}`, and every other job whose passes are in the cache). Keep passes in \
             an HTTP store (`pass_store`, for `skip: planner` workflows), whose server refuses \
             passes from these triggers, or don't run a pull request's code under them.",
            untrusted
                .iter()
                .map(|t| format!("`{t}`"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    warnings
}

/// Whether `job` skips on passes kept in the GitHub Actions cache: it has inputs, and isn't
/// planned against an HTTP store.
fn keeps_passes_in_the_cache(config: &CigenConfig, job: &Job) -> bool {
    if job.inputs.is_empty() {
        return false;
    }
    let workflow = job
        .workflow
        .as_deref()
        .and_then(|name| config.workflows.get(name))
        .map(|workflow| workflow.skip_mode())
        .unwrap_or_default();
    let planned = job.skip.unwrap_or(workflow) == SkipMode::Planner && job.matrix.is_none();
    !(planned && config.pass_store.is_some())
}

/// The triggers of `workflow` outside [`RECORDING_EVENTS`]. Its `on:` is the workflow's `github:`
/// block's, else the top-level `github:` block's; without one, the provider's default triggers
/// all record.
fn untrusted_triggers(config: &CigenConfig, workflow: &str) -> Vec<String> {
    github_triggers(config, workflow)
        .into_iter()
        .filter(|name| !RECORDING_EVENTS.contains(&name.as_str()) && name != "workflow_call")
        .collect()
}

/// The events in `workflow`'s GitHub `on:`: the workflow's `github:` block's, else the top-level
/// `github:` block's; empty without one.
pub(crate) fn github_triggers(config: &CigenConfig, workflow: &str) -> Vec<String> {
    let on = config
        .workflows
        .get(workflow)
        .and_then(|w| w.github.as_ref())
        .and_then(|block| block.get("on"))
        .or_else(|| config.github.as_ref()?.get("on"));
    let names: Vec<&str> = match on {
        Some(Value::String(event)) => vec![event.as_str()],
        Some(Value::Sequence(events)) => events.iter().filter_map(Value::as_str).collect(),
        Some(Value::Mapping(events)) => events.keys().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    names.into_iter().map(str::to_string).collect()
}

/// The `ref` a job checks out when it names a pull request's code: on the job's `checkout:`
/// settings or an `actions/checkout` step.
fn pull_request_checkout(job: &Job) -> Option<String> {
    let from_settings = job
        .checkout
        .as_ref()
        .and_then(|settings| settings.get("ref"))
        .and_then(text);
    // Every checkout step's `ref`, not only the first: a job can check out `main`, then the
    // pull request.
    let from_steps = job.steps.iter().filter_map(|step| match step {
        // Any case of `ref` sets it (#668); one set in two cases may be either.
        Step::Uses(step) if crate::checkout_options::is_checkout(&step.uses) => (step.with.iter())
            .filter(|(key, _)| key.eq_ignore_ascii_case("ref"))
            .find_map(|(_, value)| text(value).filter(|reference| names_pull_request(reference))),
        _ => None,
    });
    from_settings
        .into_iter()
        .chain(from_steps)
        .find(|reference| names_pull_request(reference))
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

/// What in a checkout `ref` names a pull request's code: its head
/// (`github.event.pull_request.head.*`, `github.head_ref`), its merge commit
/// (`github.event.pull_request.merge_commit_sha`), the head a `workflow_run` was for
/// (`github.event.workflow_run.head_sha`, `head_branch`), or one of its refs (`refs/pull/…`,
/// `pull/…`).
const PULL_REQUEST_REFS: &[&str] = &[
    "github.event.pull_request.head.",
    "github.head_ref",
    "github.event.pull_request.merge_commit_sha",
    "github.event.workflow_run.head_",
    "pull/",
];

fn names_pull_request(reference: &str) -> bool {
    let compact: String = reference.chars().filter(|c| !c.is_whitespace()).collect();
    PULL_REQUEST_REFS.iter().any(|form| compact.contains(form))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ref_names_a_pull_request_by_its_head_or_its_refs() {
        for reference in [
            "${{ github.event.pull_request.head.sha }}",
            "${{github.event.pull_request.head.ref}}",
            "${{ github.head_ref }}",
            "refs/pull/${{ github.event.issue.number }}/head",
            "pull/${{ github.event.issue.number }}/merge",
            "${{ github.event.pull_request.merge_commit_sha }}",
            "${{ github.event.workflow_run.head_sha }}",
            "${{ github.event.workflow_run.head_branch }}",
        ] {
            assert!(names_pull_request(reference), "{reference}");
        }
        for reference in ["main", "${{ github.sha }}", "${{ github.base_ref }}", ""] {
            assert!(!names_pull_request(reference), "{reference}");
        }
    }
}
