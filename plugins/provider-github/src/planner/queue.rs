//! `main` after the queue, in a workflow with the planner that runs on `merge_group` (the core's
//! `src/commands/plan_github/queue.rs` says why it's safe). Under a merge queue, a job the pull
//! request changed would otherwise run three times: on the pull request, in the merge group and
//! on `main`. Each part is added only when the workflow runs on `merge_group`, so any other
//! workflow generates as before.
//!
//! - In a merge group, the gate writes `<job> <hash>` for each job it records and uploads it as
//!   `cigen-passes-<run attempt>`. The upload fails the gate rather than record nothing in
//!   silence (`cigen validate` refuses a step's own upload of that name).
//! - On a push to the default branch, the plan job finds the run that tested this commit
//!   (`cigen plan --github-queue-run`), downloads its file, and the plan skips each job whose
//!   line holds exactly the hash the planner computed. Every step of that fails open.
//! - The gate then records `main`'s pass for each job the plan skipped that way
//!   (`queued_<job>`), so the next pull request finds it in `main`'s scope as usual.
//!
//! A job the merge group skipped on `main`'s pass isn't in its file, as it wasn't recorded
//! there; on `main` its own lookup finds that same pass. A job that saves its own record with
//! its outputs (`artifacts:`) is never in the file: its outputs aren't readable from `main`, so
//! it runs there.

use super::{HASH_OUTPUT, PLAN_JOB, Planning, shell_quote};
use crate::context::Context;
use cigen::github_events::reads_only_what_every_event_shares;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The plan job's step that finds the merge group run.
const FIND_STEP: &str = "cigen_queue";
/// Where the plan job downloads the run's passes, and where the gate writes its own.
const DIR: &str = "${{ runner.temp }}/cigen-queue";
const GATE_FILE: &str = "\"${RUNNER_TEMP}/cigen-passes/passes\"";

/// Only a push to the default branch, never under `act`.
const ON_MAIN: &str = "env.ACT != 'true' && github.event_name == 'push' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch)";

/// Whether the workflow's `on:` includes `merge_group`.
pub(crate) fn triggers_merge_group(on: Option<&Value>) -> bool {
    match on {
        Some(Value::String(event)) => event == "merge_group",
        Some(Value::Sequence(events)) => events.iter().any(|event| event == "merge_group"),
        Some(Value::Mapping(events)) => events.contains_key("merge_group"),
        _ => false,
    }
}

/// The jobs whose passes a merge group hands on: those the gate records itself, that read only
/// what every event shares, as do their workflow's `env` and `defaults` and every job they need,
/// however far back ([`shares_every_event`]). Any other job may have skipped work in the merge
/// group that it does on `main` (a step only on `push`, a deploy on `main`, a need's output that
/// says which), so it isn't handed on and runs there.
fn handed_on<'a>(planning: &'a Planning, context: &Context) -> Vec<&'a str> {
    if !reads_only_what_every_event_shares(&context.workflow_env_text) {
        return Vec::new();
    }
    planning
        .planned
        .keys()
        .copied()
        .filter(|name| {
            planning.records(name)
                && !planning.saves_own_record(name)
                && shares_every_event(planning, name, &mut BTreeSet::new())
        })
        .collect()
}

/// Whether job `name` and every job it needs, however far back, read only what every event
/// shares: their config's values (steps, `env`, `if:` and the rest, modules' steps included), not
/// cigen's own steps. A need cigen doesn't know fails closed.
fn shares_every_event<'a>(
    planning: &'a Planning,
    name: &'a str,
    seen: &mut BTreeSet<&'a str>,
) -> bool {
    if !seen.insert(name) {
        return true;
    }
    let Some(job) = planning.jobs.iter().find(|job| job.id == name) else {
        return false;
    };
    let values = |map: &BTreeMap<String, String>| map.values().cloned().collect::<Vec<_>>();
    let text = format!(
        "{:?} {:?} {:?} {:?} {:?} {:?}",
        job.steps,
        values(&job.env),
        values(&job.extra),
        values(&job.checkout),
        job.matrix,
        job.matrix_rows
    );
    reads_only_what_every_event_shares(&text)
        && job
            .needs
            .iter()
            .all(|need| shares_every_event(planning, need, seen))
}

/// The plan job's steps between the lookups and the plan: find the run, download its passes.
pub(super) fn plan_steps(context: &Context) -> Vec<Value> {
    if !context.merge_queue {
        return Vec::new();
    }
    let mut env = Mapping::new();
    env.insert("CIGEN_GITHUB_TOKEN".into(), "${{ github.token }}".into());
    let mut find = Mapping::new();
    find.insert(
        "name".into(),
        "Find the merge group that tested this commit".into(),
    );
    find.insert("id".into(), FIND_STEP.into());
    find.insert("if".into(), Value::String(format!("${{{{ {ON_MAIN} }}}}")));
    find.insert("continue-on-error".into(), Value::Bool(true));
    find.insert("env".into(), Value::Mapping(env));
    find.insert("run".into(), "cigen plan --github-queue-run\n".into());

    let mut with = Mapping::new();
    with.insert(
        "name".into(),
        Value::String(format!("${{{{ steps.{FIND_STEP}.outputs.artifact }}}}")),
    );
    with.insert("path".into(), DIR.into());
    with.insert(
        "run-id".into(),
        Value::String(format!("${{{{ steps.{FIND_STEP}.outputs.run_id }}}}")),
    );
    with.insert("github-token".into(), "${{ github.token }}".into());
    let mut download = Mapping::new();
    download.insert("name".into(), "Download the merge group's passes".into());
    download.insert(
        "if".into(),
        Value::String(format!(
            "${{{{ {ON_MAIN} && steps.{FIND_STEP}.outputs.run_id != '' }}}}"
        )),
    );
    // A missing or expired artifact means no passes: every job is planned as usual.
    download.insert("continue-on-error".into(), Value::Bool(true));
    download.insert("uses".into(), cigen::actions::DOWNLOAD_ARTIFACT.into());
    download.insert("with".into(), Value::Mapping(with));
    vec![Value::Mapping(find), Value::Mapping(download)]
}

/// The plan step's arguments that read the passes: the file, the run, and each job's hash
/// (already given with a pass store).
pub(super) fn decide_args(planning: &Planning, context: &Context) -> Vec<String> {
    if !context.merge_queue {
        return Vec::new();
    }
    let mut args = vec![
        format!("--queue-passes \"{DIR}/passes\""),
        format!("--queue-run \"${{{{ steps.{FIND_STEP}.outputs.run_id }}}}\""),
    ];
    if context.pass_store.is_none() {
        for name in handed_on(planning, context) {
            args.push(format!(
                "--hash \"{name}=${{{{ steps.hashes.outputs.hash_{name} }}}}\""
            ));
        }
    }
    args
}

/// The plan job's `queued_<job>` outputs, which the gate reads.
pub(super) fn plan_outputs(planning: &Planning, context: &Context) -> Vec<(String, String)> {
    if !context.merge_queue {
        return Vec::new();
    }
    handed_on(planning, context)
        .into_iter()
        .map(|name| {
            (
                format!("queued_{name}"),
                format!("${{{{ steps.decide.outputs.queued_{name} }}}}"),
            )
        })
        .collect()
}

/// The plan job's permissions with a merge queue: the workflow's own, if it sets any, with
/// `actions: read` added to read the merge group's run and artifact; else what the plan job
/// needs (`contents: read` to check out, `actions: read`). A job's block replaces the
/// workflow's for that job only, so the workflow's other jobs keep theirs.
pub(super) fn permissions(context: &Context, store: Option<Value>) -> Option<Value> {
    if !context.merge_queue {
        return store;
    }
    let mut permissions = match store.or_else(|| context.workflow_permissions.clone()) {
        // `read-all` and `write-all` read the Actions API already.
        Some(Value::String(all)) => return Some(Value::String(all)),
        Some(Value::Mapping(permissions)) => permissions,
        _ => {
            let mut permissions = Mapping::new();
            permissions.insert("contents".into(), "read".into());
            permissions
        }
    };
    if permissions.get("actions").and_then(Value::as_str) != Some("write") {
        permissions.insert("actions".into(), "read".into());
    }
    Some(Value::Mapping(permissions))
}

/// Whether the gate records job `name` on `main` because the plan skipped it on the merge
/// group's pass, as a condition, and the hash it records then.
pub(super) fn queued_record(planning: &Planning, context: &Context, name: &str) -> Option<String> {
    (context.merge_queue
        && handed_on(planning, context)
            .into_iter()
            .any(|handed| handed == name))
    .then(|| {
        format!(
            "(needs.{PLAN_JOB}.outputs.queued_{name} == 'true' && needs.{name}.result == 'skipped')"
        )
    })
}

/// The hash the gate records for job `name`: its own, or the plan's when it skipped on the
/// merge group's pass.
pub(super) fn record_hash(context: &Context, name: &str) -> String {
    if context.merge_queue {
        format!("needs.{name}.outputs.{HASH_OUTPUT} || needs.{PLAN_JOB}.outputs.hash_{name}")
    } else {
        format!("needs.{name}.outputs.{HASH_OUTPUT}")
    }
}

/// The gate's steps in a merge group: the passes file, then its upload.
pub(super) fn gate_steps(
    planning: &Planning,
    context: &Context,
    passed: impl Fn(&str) -> String,
) -> Vec<Value> {
    if !context.merge_queue {
        return Vec::new();
    }
    let condition = "${{ env.ACT != 'true' && github.event_name == 'merge_group' }}";
    let mut env = Mapping::new();
    let mut script = format!("mkdir -p \"${{RUNNER_TEMP}}/cigen-passes\"\n: > {GATE_FILE}\n");
    for (index, name) in handed_on(planning, context).into_iter().enumerate() {
        let variable = format!("CIGEN_PASS_{index}");
        env.insert(
            Value::String(variable.clone()),
            Value::String(format!(
                "${{{{ {} && needs.{name}.outputs.{HASH_OUTPUT} || '' }}}}",
                passed(name)
            )),
        );
        script.push_str(&format!(
            "if [ -n \"${variable}\" ]; then printf '%s %s\\n' {} \"${variable}\" >> {GATE_FILE}; fi\n",
            shell_quote(name)
        ));
    }
    let mut write = Mapping::new();
    write.insert("name".into(), "List the jobs that passed".into());
    write.insert("if".into(), condition.into());
    write.insert("env".into(), Value::Mapping(env));
    write.insert("run".into(), Value::String(script));

    let mut with = Mapping::new();
    with.insert(
        "name".into(),
        "cigen-passes-${{ github.run_attempt }}".into(),
    );
    with.insert(
        "path".into(),
        "${{ runner.temp }}/cigen-passes/passes".into(),
    );
    with.insert("if-no-files-found".into(), "error".into());
    with.insert("retention-days".into(), Value::Number(1.into()));
    let mut upload = Mapping::new();
    upload.insert(
        "name".into(),
        "Hand the passes to the default branch".into(),
    );
    upload.insert("if".into(), condition.into());
    // No `continue-on-error`: a name already taken fails the gate, never records in silence.
    upload.insert("uses".into(), cigen::actions::UPLOAD_ARTIFACT.into());
    upload.insert("with".into(), Value::Mapping(with));
    vec![Value::Mapping(write), Value::Mapping(upload)]
}
