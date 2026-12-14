//! The gate's record steps: one `cigen record` for a pass store, or a marker and a cache save per
//! job for the Actions cache. Neither runs under `act` (`env.ACT != 'true'`): a pass from a local
//! run would skip the job in CI.

use super::super::{
    HASH_OUTPUT, PASSED, PLAN_JOB, Planning, UNCHECKED, marker_path, pass_key, shell_quote,
};
use crate::context::{Context, PassStore};
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

/// The plan job succeeded. The gate records no pass otherwise: each job then ran without a plan,
/// so with no hash to `--expect`, and a planned job leaves `install.sh` to the plan job's check
/// (`shared_files::insert_check`), so the hash it outputs may come from a cigen nothing checked.
/// A pass recorded under it could skip a later run. Such a run's jobs all ran, so not recording
/// them costs a rerun next time, never a false skip.
fn plan_succeeded() -> String {
    format!("needs.{PLAN_JOB}.result == 'success'")
}

/// Whether the gate records job `name`: it passed in this run ([`passed`]), or, on `main`, the
/// plan skipped it on the merge group's pass of this commit (`queue.rs`).
fn records(planning: &Planning, context: &Context, name: &str) -> String {
    match super::super::queue::queued_record(planning, context, name) {
        Some(queued) => format!("(({}) || {queued})", passed(planning, name)),
        None => passed(planning, name),
    }
}

/// Whether job `name` passed (every step succeeded, so not a failure hidden by job-level
/// `continue-on-error`) with a hash, and may record it (`Planning::needs_passed`), as a
/// condition.
pub(super) fn passed(planning: &Planning, name: &str) -> String {
    let mut condition = format!(
        "needs.{name}.result == 'success' && needs.{name}.outputs.{PASSED} == 'true' && needs.{name}.outputs.{HASH_OUTPUT} != ''"
    );
    // A GitHub matrix: no entry failed its toolchain or action-ref check (`UNCHECKED`).
    if planning
        .planned
        .get(name)
        .is_some_and(|job| cigen::planning::runs_github_matrix(job))
    {
        condition.push_str(&format!(" && needs.{name}.outputs.{UNCHECKED} != 'true'"));
    }
    if let Some(needs) = planning.needs_passed(name) {
        condition.push_str(&format!(" && {needs}"));
    }
    condition
}

/// Records every planned job that passed with one `cigen record` (cigen is installed before),
/// only under a trigger that runs its own ref's code (with a bucket, only a push to a trusted
/// branch: the run that holds the write key). A job that didn't pass gets an empty hash, which
/// `cigen record` skips. `continue-on-error`, so a record never fails the gate.
pub(super) fn store_steps(store: &PassStore, planning: &Planning, context: &Context) -> Vec<Value> {
    // Never from a local `act` run: a pass from someone's machine, its tools and secrets, would
    // skip the job in CI. `cigen record` refuses under `act` too.
    let condition = match &store.s3 {
        Some(s3) => format!(
            "${{{{ env.ACT != 'true' && {} && {} }}}}",
            plan_succeeded(),
            s3.trusted_push()
        ),
        None => format!(
            "env.ACT != 'true' && {} && {}",
            plan_succeeded(),
            recording_event()
        ),
    };
    let mut steps = Vec::new();
    let mut script = format!("cigen record {}", store.args());
    if let Some(s3) = &store.s3 {
        for branch in &s3.trusted_branches {
            script.push_str(&format!(" --trusted-branch {}", shell_quote(branch)));
        }
    }
    let mut env = store.env();
    // A job the gate can never record (`Planning::records`) gets no `--job`.
    let recordable = planning
        .planned
        .keys()
        .filter(|name| planning.records(name));
    for (index, name) in recordable.enumerate() {
        let variable = format!("CIGEN_HASH_{index}");
        env.insert(
            Value::String(variable.clone()),
            Value::String(format!(
                "${{{{ {} && {} || '' }}}}",
                records(planning, context, name),
                grouped(
                    super::super::queue::record_hash(planning, context, name),
                    context
                )
            )),
        );
        script.push_str(&format!(" \\\n  --job \"{name}=${variable}\""));
    }
    script.push('\n');
    let mut record = Mapping::new();
    record.insert("name".into(), "Record the jobs that passed".into());
    record.insert("if".into(), Value::String(condition));
    record.insert("continue-on-error".into(), Value::Bool(true));
    record.insert("env".into(), Value::Mapping(env));
    record.insert("run".into(), Value::String(script));
    steps.push(Value::Mapping(record));
    steps
}

/// The id of the gate's record step, whose `hash_<n>` outputs its saves read.
const RECORD_STEP: &str = "cigen_record";

/// One step that records every planned job that passed, then a cache save per job. Each job's
/// condition and hash reach the step as one variable, `CIGEN_HASH_<n>`, which is empty unless
/// the job passed: the step writes that job's marker and gives the hash as its output
/// `hash_<n>`, and the job's save runs only with that output. One step, so a planned job adds
/// a variable, a line and a save to the gate, rather than a record step of its own (#490).
/// Only under a trigger that runs its own ref's code, and never under `act`.
pub(super) fn cache_steps(planning: &Planning, context: &Context) -> Vec<Value> {
    use super::super::queue::RECORD_PASSES_INIT;
    let queue = context.merge_queue;
    // A job the gate can never record (`Planning::records`) gets no line, nor does one that
    // saves its own record with its outputs (`restore.rs`).
    let recorded: Vec<&str> = (planning.planned.keys().copied())
        .filter(|name| planning.records(name) && !planning.saves_own_record(name))
        .collect();
    if recorded.is_empty() {
        return Vec::new();
    }
    let init = if queue { RECORD_PASSES_INIT } else { "" };
    // In a merge group, a job handed on to the default branch adds its line to the passes file.
    let passes = if queue {
        "  if [ \"${4:-}\" = queue ] && [ \"${GITHUB_EVENT_NAME:-}\" = merge_group ]; then\n    \
         printf '%s %s\\n' \"$1\" \"$JOB_HASH\" >> \"${RUNNER_TEMP}/cigen-passes/passes\"\n  fi\n"
    } else {
        ""
    };
    let mut script = format!(
        "{init}record() {{\n  JOB_HASH=$2\n{}  echo \"hash_$3=$JOB_HASH\" >> \"$GITHUB_OUTPUT\"\n{passes}}}\n",
        indent(&crate::state_paths::record_lines("$1"))
    );
    let mut env = Mapping::new();
    let mut saves = Vec::new();
    for (index, name) in recorded.into_iter().enumerate() {
        let variable = format!("CIGEN_HASH_{index}");
        // Only a job that passed (every step succeeded, so not a failure hidden by job-level
        // `continue-on-error`).
        env.insert(
            Value::String(variable.clone()),
            Value::String(format!(
                "${{{{ {} && {} || '' }}}}",
                records(planning, context, name),
                grouped(
                    super::super::queue::record_hash(planning, context, name),
                    context
                )
            )),
        );
        let queued = if super::super::queue::hands_on(planning, context, name) {
            " queue"
        } else {
            ""
        };
        script.push_str(&format!(
            "[ -z \"${variable}\" ] || record {} \"${variable}\" {index}{queued}\n",
            shell_quote(name)
        ));
        let hash = format!("steps.{RECORD_STEP}.outputs.hash_{index}");
        let mut with = Mapping::new();
        with.insert("path".into(), Value::String(marker_path(name)));
        with.insert("key".into(), Value::String(pass_key(name, &hash)));
        let mut save = Mapping::new();
        save.insert("name".into(), Value::String(format!("Save {name}")));
        save.insert("if".into(), Value::String(format!("{hash} != ''")));
        // A record that can't be saved costs a rerun later, never the check.
        save.insert("continue-on-error".into(), Value::Bool(true));
        save.insert("uses".into(), cigen::actions::CACHE_SAVE.into());
        save.insert("with".into(), Value::Mapping(with));
        saves.push(Value::Mapping(save));
    }
    let mut record = Mapping::new();
    record.insert("name".into(), "Record the jobs that passed".into());
    record.insert("id".into(), RECORD_STEP.into());
    // Never from a local `act` run: a pass from someone's machine would skip the job in CI.
    record.insert(
        "if".into(),
        Value::String(format!(
            "env.ACT != 'true' && {} && {}",
            plan_succeeded(),
            recording_event()
        )),
    );
    record.insert("continue-on-error".into(), Value::Bool(true));
    record.insert("env".into(), Value::Mapping(env));
    record.insert("run".into(), Value::String(script));
    let mut steps = vec![Value::Mapping(record)];
    steps.extend(saves);
    steps
}

/// `text`'s lines, each indented by two spaces.
fn indent(text: &str) -> String {
    text.lines().map(|line| format!("  {line}\n")).collect()
}

/// `hash` as one operand of `&&`: a merge queue's `a || b` fallback needs parentheses there, and a
/// single output doesn't (so a workflow without a merge queue keeps its exact text).
fn grouped(hash: String, context: &Context) -> String {
    if context.merge_queue {
        format!("({hash})")
    } else {
        hash
    }
}
