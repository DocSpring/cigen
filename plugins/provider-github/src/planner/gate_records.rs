//! The gate's record steps: one `cigen record` for a pass store, or a marker and a cache save per
//! job for the Actions cache. Neither runs under `act` (`env.ACT != 'true'`): a pass from a local
//! run would skip the job in CI.

use super::super::{HASH_OUTPUT, PASSED, Planning, UNCHECKED, marker_path, pass_key, shell_quote};
use crate::context::{Context, PassStore};
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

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
        Some(s3) => format!("${{{{ env.ACT != 'true' && {} }}}}", s3.trusted_push()),
        None => format!("env.ACT != 'true' && {}", recording_event()),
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
                grouped(super::super::queue::record_hash(context, name), context)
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

/// Where the gate writes the record script, once, for every job's record step: each step is
/// one line, so a wide workflow stays under GitHub's size limit (#281).
const GATE_RECORD_SH: &str = "\"${RUNNER_TEMP:-/tmp}/cigen/record.sh\"";

/// The step that writes [`GATE_RECORD_SH`]: the same script as `.github/cigen/record.sh`, which
/// the gate can't run, as it has no checkout.
fn write_record_script(queue: bool) -> Value {
    use super::super::queue::{RECORD_PASSES, RECORD_PASSES_INIT};
    let (init, passes) = if queue {
        (RECORD_PASSES_INIT, RECORD_PASSES)
    } else {
        ("", "")
    };
    let mut step = Mapping::new();
    step.insert("name".into(), "Write the record script".into());
    step.insert("if".into(), Value::String(recording_event()));
    step.insert(
        "run".into(),
        Value::String(format!(
            "{init}mkdir -p {}\ncat > {GATE_RECORD_SH} <<'CIGEN_RECORD'\n{}{passes}CIGEN_RECORD\n",
            crate::state_paths::STATE_DIR_SH,
            crate::scripts::record_script("$1"),
        )),
    );
    Value::Mapping(step)
}

/// A marker and a cache save per planned job that passed, after the step that writes the
/// record script.
pub(super) fn cache_steps(planning: &Planning, context: &Context) -> Vec<Value> {
    let mut steps = Vec::new();
    // Under a merge queue, each save reads its record step's outcome and hash rather than
    // repeating them, which keeps a planned job's bytes down (#490).
    let queue = context.merge_queue;
    // A job the gate can never record (`Planning::records`) gets no steps, nor does one that
    // saves its own record with its outputs (`restore.rs`).
    let recorded = (planning.planned.keys())
        .filter(|name| planning.records(name) && !planning.saves_own_record(name));
    for (index, name) in recorded.enumerate() {
        let hash = super::super::queue::record_hash(context, name);
        let id = format!("record_{index}");
        // Only a job that passed (every step succeeded, so not a failure hidden by job-level
        // `continue-on-error`), and only under a trigger that runs its own ref's code.
        let records = format!(
            "{} && {}",
            records(planning, context, name),
            recording_event()
        );

        let mut env = Mapping::new();
        env.insert(
            "JOB_HASH".into(),
            Value::String(format!("${{{{ {hash} }}}}")),
        );
        let handed = super::super::queue::hands_on(planning, context, name);
        let mut record = Mapping::new();
        record.insert("name".into(), Value::String(format!("Record {name}")));
        if queue {
            record.insert("id".into(), Value::String(id.clone()));
        }
        record.insert("if".into(), Value::String(records.clone()));
        record.insert("env".into(), Value::Mapping(env));
        let queued = if handed { " queue" } else { "" };
        record.insert(
            "run".into(),
            Value::String(format!("sh {GATE_RECORD_SH} {name}{queued}\n")),
        );
        steps.push(Value::Mapping(record));

        let (saves, key) = if queue {
            (
                format!("steps.{id}.outcome == 'success'"),
                format!("steps.{id}.outputs.hash"),
            )
        } else {
            (records, hash)
        };
        let mut with = Mapping::new();
        with.insert("path".into(), Value::String(marker_path(name)));
        with.insert("key".into(), Value::String(pass_key(name, &key)));
        let mut save = Mapping::new();
        save.insert("name".into(), Value::String(format!("Save {name}")));
        save.insert(
            "if".into(),
            Value::String(format!("env.ACT != 'true' && {saves}")),
        );
        // A record that can't be saved costs a rerun later, never the check.
        save.insert("continue-on-error".into(), Value::Bool(true));
        save.insert("uses".into(), cigen::actions::CACHE_SAVE.into());
        save.insert("with".into(), Value::Mapping(with));
        steps.push(Value::Mapping(save));
    }
    if !steps.is_empty() {
        steps.insert(0, write_record_script(queue));
    }
    steps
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
