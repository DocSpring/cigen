//! The `cigen_gate` job: the workflow's one required check. It needs every job and runs whatever
//! happened (`always()`). It records a pass for each planned job that passed (in the GitHub
//! Actions cache, or with `cigen record` in the config's `pass_store`), then `cigen gate-check`
//! judges the run: it fails when any job failed or was cancelled, or skipped for no reason a skip
//! may have (`cigen::gate`: the plan, the job's own `if`, or that of a job it needs). Recording
//! never decides the check: a record that fails is a warning, and the check judges the jobs alone.
//!
//! What GitHub does when a run is cancelled (MOCK_CI.md cites the run): a running job ends
//! `cancelled`, and every job that hadn't started and has no `always()` or `cancelled()` in its
//! `if` ends `cancelled` too, not `skipped`, so the gate sees `cancelled` in `needs`. The gate
//! itself starts afterwards, and in its steps `cancelled()` is false: the check runs, and fails
//! on those results. A cancel that arrives while the gate runs ends the gate `cancelled`, never
//! green, whatever its steps do.
//!
//! The gate needs `cigen_plan` too, to read each planned job's plan: a job that skipped without a
//! `skip` plan fails it. The planner's own result never does: a planner that fails or times out
//! runs every job, and the gate judges them. GitHub's `needs` context holds only a job's own
//! needs, so the gate reads each job's result and plan through one environment variable each,
//! fixed words only (`success`, `skip`), never a job's outputs.
//!
//! The check needs cigen on the runner: from the `cigen_install` job's artifact, or the release.
//! If it can't be installed, the check fails, saying so: the gate fails closed, even when the
//! runner already has a cigen on its `PATH`.
use super::plan_job::{install_steps, store_permissions};
use super::{
    HASH_OUTPUT, PASSED, PLAN_JOB, Planning, UNPLANNED, marker_path, pass_key, shell_quote,
};
use crate::context::{Context, PassStore};
use anyhow::Result;
use cigen::gate::skip_rules;
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

pub(super) fn render(planning: &Planning, context: &Context) -> Result<Mapping> {
    let mut steps = vec![Value::Mapping(unplanned_step())];
    // The check needs cigen whatever the run: installed first, where recording into a pass
    // store uses it too, and never failing the steps after it. Each step has an id, so the check
    // reads its outcome (`continue-on-error` hides a failure from its conclusion, not its outcome).
    let mut installs = Vec::new();
    for step in install_steps(planning, context, crate::scripts::StepScripts::Inline)? {
        let Value::Mapping(mut step) = step else {
            continue;
        };
        let id = format!("{INSTALL_STEP}_{}", installs.len());
        step.insert("id".into(), Value::String(id.clone()));
        installs.push(id);
        step.insert("if".into(), "${{ !cancelled() }}".into());
        step.insert("continue-on-error".into(), Value::Bool(true));
        steps.push(Value::Mapping(step));
    }
    steps.extend(match &context.pass_store {
        Some(store) => store_steps(store, planning),
        None => cache_steps(planning),
    });
    steps.push(Value::Mapping(check_step(planning, &installs)?));

    let mut needs: Vec<Value> = planning
        .jobs
        .iter()
        .map(|job| job.id.clone().into())
        .collect();
    needs.push(PLAN_JOB.into());
    let mut job = Mapping::new();
    job.insert("needs".into(), Value::Sequence(needs));
    job.insert("if".into(), "${{ always() }}".into());
    job.insert(
        "runs-on".into(),
        context.planner_runs_on(planning.workflow()),
    );
    if let Some(store) = &context.pass_store {
        job.insert(
            "permissions".into(),
            store_permissions(planning, false, store.uses_oidc()),
        );
        if let Some(s3) = &store.s3 {
            // Named only where the bucket may be written, so its write key replaces the
            // repository's read key there and nowhere else. A pull request's gate names none:
            // the environment's deployment branches (the trusted branches) would refuse it.
            // `deployment: false` keeps those rules (cigen-dev/env-branch-probe) and creates no
            // deployment.
            let mut environment = Mapping::new();
            environment.insert(
                "name".into(),
                Value::String(format!(
                    "${{{{ {} && '{}' || '' }}}}",
                    s3.trusted_push(),
                    s3.write_environment
                )),
            );
            environment.insert("deployment".into(), Value::Bool(false));
            job.insert("environment".into(), Value::Mapping(environment));
        }
    }
    job.insert("steps".into(), Value::Sequence(steps));
    Ok(job)
}

/// Whether job `name` passed (every step succeeded, so not a failure hidden by job-level
/// `continue-on-error`) with a hash, and may record it (`Planning::needs_passed`), as a
/// condition.
fn passed(planning: &Planning, name: &str) -> String {
    let mut condition = format!(
        "needs.{name}.result == 'success' && needs.{name}.outputs.{PASSED} == 'true' && needs.{name}.outputs.{HASH_OUTPUT} != ''"
    );
    if let Some(needs) = planning.needs_passed(name) {
        condition.push_str(&format!(" && {needs}"));
    }
    condition
}

/// Records every planned job that passed with one `cigen record` (cigen is installed before),
/// only under a trigger that runs its own ref's code (with a bucket, only a push to a trusted
/// branch: the run that holds the write key). A job that didn't pass gets an empty hash, which
/// `cigen record` skips. `continue-on-error`, so a record never fails the gate.
fn store_steps(store: &PassStore, planning: &Planning) -> Vec<Value> {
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
                "${{{{ {} && needs.{name}.outputs.{HASH_OUTPUT} || '' }}}}",
                passed(planning, name)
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

/// A marker and a cache save per planned job that passed.
fn cache_steps(planning: &Planning) -> Vec<Value> {
    let mut steps = Vec::new();
    // A job the gate can never record (`Planning::records`) gets no steps.
    for name in planning
        .planned
        .keys()
        .filter(|name| planning.records(name))
    {
        let hash = format!("needs.{name}.outputs.{HASH_OUTPUT}");
        // Only a job that passed (every step succeeded, so not a failure hidden by job-level
        // `continue-on-error`), and only under a trigger that runs its own ref's code.
        let records = format!("{} && {}", passed(planning, name), recording_event());

        let mut env = Mapping::new();
        env.insert(
            "JOB_HASH".into(),
            Value::String(format!("${{{{ {hash} }}}}")),
        );
        let mut record = Mapping::new();
        record.insert("name".into(), Value::String(format!("Record {name}")));
        record.insert("if".into(), Value::String(records.clone()));
        record.insert("env".into(), Value::Mapping(env));
        record.insert(
            "run".into(),
            Value::String(format!(
                "set -e\nmkdir -p {path}\ndate > \"{path}/$JOB_HASH\"\n",
                path = marker_path(name)
            )),
        );
        steps.push(Value::Mapping(record));

        let mut with = Mapping::new();
        with.insert("path".into(), Value::String(marker_path(name)));
        with.insert("key".into(), Value::String(pass_key(name, &hash)));
        let mut save = Mapping::new();
        save.insert("name".into(), Value::String(format!("Save {name}")));
        save.insert(
            "if".into(),
            Value::String(format!("env.ACT != 'true' && {records}")),
        );
        // A record that can't be saved costs a rerun later, never the check.
        save.insert("continue-on-error".into(), Value::Bool(true));
        save.insert("uses".into(), "actions/cache/save@v4".into());
        save.insert("with".into(), Value::Mapping(with));
        steps.push(Value::Mapping(save));
    }

    steps
}

/// Warns when a planned job ran without a plan: the planner failed, was cancelled, timed out,
/// didn't run or wrote nothing, so skipping was off and the plan skipped no job. The gate doesn't
/// need the planner (its failure would fail the check), so it reads the jobs' outputs. A warning
/// only: the check still judges the jobs alone, and nothing skips because of it.
fn unplanned_step() -> Mapping {
    let message = format!(
        "{PLAN_JOB} made no plan for this run (it failed, was cancelled, timed out or didn't run), \
         so skipping was off and the plan skipped no job. This check still judges the jobs' own \
         results. Look at the {PLAN_JOB} job to get skipping back."
    );
    let mut step = Mapping::new();
    step.insert("name".into(), "Warn if the planner made no plan".into());
    step.insert(
        "if".into(),
        Value::String(format!(
            "${{{{ contains(needs.*.outputs.{UNPLANNED}, 'true') }}}}"
        )),
    );
    step.insert("continue-on-error".into(), Value::Bool(true));
    step.insert(
        "run".into(),
        Value::String(format!(
            "echo \"::warning title=Skipping was off::{message}\"\n\
             echo \"## Skipping was off\" >> \"$GITHUB_STEP_SUMMARY\"\n\
             echo \"{message}\" >> \"$GITHUB_STEP_SUMMARY\"\n"
        )),
    );
    step
}

/// The ids of the gate's install steps start with this, and a number.
const INSTALL_STEP: &str = "cigen_gate_install";

/// `cigen gate-check` over every job, with the skips each may have. Each job's result, and a
/// planned job's plan, reach it through the environment: fixed words, never a job's outputs.
///
/// It runs only when each of the `installs` steps succeeded, and fails otherwise: a cigen already
/// on the runner's `PATH` (a self-hosted runner's, perhaps an old one) never stands in for one
/// that failed to install. A successful install puts its own first on `PATH` (`$GITHUB_PATH`).
fn check_step(planning: &Planning, installs: &[String]) -> Result<Mapping> {
    let planned = planning.planned.keys().copied().collect();
    let rules = skip_rules(planning.jobs, &planned)?;
    anyhow::ensure!(
        !installs.is_empty(),
        "the gate has no step that installs cigen"
    );
    let mut env = Mapping::new();
    let installed = installs
        .iter()
        .map(|id| format!("steps.{id}.outcome == 'success'"))
        .collect::<Vec<_>>()
        .join(" && ");
    env.insert(
        "CIGEN_GATE_INSTALLED".into(),
        Value::String(format!("${{{{ {installed} }}}}")),
    );
    // A failed planner explains the skips it causes (`cigen::gate`).
    env.insert(
        "CIGEN_GATE_PLANNER".into(),
        Value::String(format!("${{{{ needs.{PLAN_JOB}.result }}}}")),
    );
    let mut script = String::from(
        "if [ \"$CIGEN_GATE_INSTALLED\" != true ]; then\n  \
         echo \"::error title=cigen gate::cigen couldn't be installed on this runner, so the gate can't \
         check the jobs' results: see the install step above\"\n  exit 1\nfi\ncigen gate-check",
    );
    for (index, job) in planning.jobs.iter().enumerate() {
        let name = &job.id;
        env.insert(
            Value::String(format!("CIGEN_GATE_RESULT_{index}")),
            Value::String(format!("${{{{ needs.{name}.result }}}}")),
        );
        if planning.is_planned(name) {
            env.insert(
                Value::String(format!("CIGEN_GATE_PLAN_{index}")),
                Value::String(format!("${{{{ needs.{PLAN_JOB}.outputs.plan_{name} }}}}")),
            );
        }
        script.push_str(&format!(
            " \\\n  --job {}",
            shell_quote(&format!("{name}={}", rules[name.as_str()]))
        ));
        // Which jobs the planner plans comes from the command, never the environment, which a
        // workflow's own `env:` can add to.
        if planning.is_planned(name) {
            script.push_str(&format!(" --planned {}", shell_quote(name)));
        }
    }
    script.push('\n');
    let mut check = Mapping::new();
    check.insert("name".into(), "Check the jobs' results".into());
    check.insert("if".into(), "${{ !cancelled() }}".into());
    check.insert("env".into(), Value::Mapping(env));
    check.insert("run".into(), Value::String(script));
    Ok(check)
}

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
