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
//! needs, so the gate reads the jobs' results through one environment variable, a list in
//! `--job` order, and their plans through another, the planner's `plans` output: fixed words
//! only (`success`, `skip`), never a job's outputs.
//!
//! The check needs cigen on the runner: from the `cigen_install` job's artifact, or the release.
//! If it can't be installed, the check fails, saying so: the gate fails closed, even when the
//! runner already has a cigen on its `PATH`.
use super::plan_job::{install_steps, store_permissions};
use super::{PLAN_JOB, Planning, UNPLANNED, shell_quote};
use crate::context::Context;
use anyhow::Result;
use cigen::gate::skip_rules;
use cigen::plugin::protocol::JobDefinition;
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
        Some(store) => records::store_steps(store, planning, context),
        None => records::cache_steps(planning, context),
    });
    steps.extend(super::queue::gate_steps(planning, context, |name| {
        records::passed(planning, name)
    }));
    steps.push(Value::Mapping(check_step(planning, &installs)?));

    let mut needs: Vec<Value> = checked(planning).map(|job| job.id.clone().into()).collect();
    needs.extend(
        planning
            .stand_ins()
            .map(|job| crate::stand_in::name(&job.id).into()),
    );
    needs.push(PLAN_JOB.into());
    let mut job = Mapping::new();
    // The check it reports under: the job's id, or the workflow's `gate_name` (#577), such as the
    // required check a project already has.
    if let Some(name) = context.gate_names.get(planning.workflow()) {
        job.insert("name".into(), Value::String(name.clone()));
    }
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
/// The jobs the gate waits for and checks: every one but a job that waits for others whatever
/// their result (#846). That job reports on the run: it runs after a failure, and its success
/// stands in for nothing, so a failure it follows still fails the gate.
fn checked<'p>(planning: &'p Planning) -> impl Iterator<Item = &'p JobDefinition> + 'p {
    planning.jobs.iter().filter(|job| !job.after_finished)
}

const INSTALL_STEP: &str = "cigen_gate_install";

/// `cigen gate-check` over every job, with the skips each may have. The jobs' results, and the
/// planned jobs' plans, reach it through the environment: fixed words, never a job's outputs.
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
    // Every plan, from the planner's one output that holds them all.
    env.insert(
        "CIGEN_GATE_PLANS".into(),
        Value::String(format!(
            "${{{{ needs.{PLAN_JOB}.outputs.{} }}}}",
            super::plan_outputs::PLANS
        )),
    );
    let mut script = String::from(
        "if [ \"$CIGEN_GATE_INSTALLED\" != true ]; then\n  \
         echo \"::error title=cigen gate::cigen couldn't be installed on this runner, so the gate can't \
         check the jobs' results: see the install step above\"\n  exit 1\nfi\ncigen gate-check",
    );
    // Each job's result, in `--job` order, in one variable.
    let mut results = Vec::new();
    for job in checked(planning) {
        let name = &job.id;
        results.push(format!("needs.{name}.result"));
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
    // Each stand-in (`when_skipped:`) runs exactly when its job's plan is `skip`, so it may skip
    // only when the plan ran the job, or made no plan; and it fails the gate when it fails. It
    // reads its job's plan.
    for job in planning.stand_ins() {
        let stand_in = crate::stand_in::name(&job.id);
        results.push(format!("needs.{stand_in}.result"));
        script.push_str(&format!(
            " \\\n  --job {} --plan-of {}",
            shell_quote(&format!(
                "{stand_in}={}",
                stand_in_rule(rules[job.id.as_str()].rule)
            )),
            shell_quote(&format!("{stand_in}={}", job.id))
        ));
    }
    // Each job's own `if`, evaluated again in this run (`cigen::gate::own`), in the same order:
    // the gate takes one that was false, never one that was true, to explain a skip.
    let checked_ids: std::collections::BTreeSet<&str> =
        checked(planning).map(|job| job.id.as_str()).collect();
    let mut owns = Vec::new();
    for job in checked(planning) {
        let own = cigen::planning::condition::configured_condition(job)?
            .and_then(|condition| cigen::gate::own::expressions(&condition, &checked_ids));
        owns.push(match own {
            Some([passed, skipped, failed]) => {
                format!("format('{{0}}{{1}}{{2}}', {passed}, {skipped}, {failed})")
            }
            None => "'-'".to_string(),
        });
    }
    owns.extend(planning.stand_ins().map(|_| "'-'".to_string()));
    if owns.iter().any(|own| own != "'-'") {
        let slots: Vec<String> = (0..owns.len())
            .map(|index| format!("{{{index}}}"))
            .collect();
        env.insert(
            "CIGEN_GATE_OWN".into(),
            Value::String(format!(
                "${{{{ format('{}', {}) }}}}",
                slots.join(","),
                owns.join(", ")
            )),
        );
    }
    let slots: Vec<String> = (0..results.len())
        .map(|index| format!("{{{index}}}"))
        .collect();
    env.insert(
        "CIGEN_GATE_RESULTS".into(),
        Value::String(format!(
            "${{{{ format('{}', {}) }}}}",
            slots.join(","),
            results.join(", ")
        )),
    );
    script.push('\n');
    let mut check = Mapping::new();
    check.insert("name".into(), "Check the jobs' results".into());
    check.insert("if".into(), "${{ !cancelled() }}".into());
    check.insert("env".into(), Value::Mapping(env));
    check.insert("run".into(), Value::String(script));
    Ok(check)
}

/// A stand-in's rule: its job's own `if` holds for it too, so when that `if` may be false, any
/// skip is explained (`if`); otherwise only one where the plan didn't skip its job (`stand_in`).
fn stand_in_rule(job_rule: cigen::gate::SkipRule) -> cigen::gate::SkipRule {
    if job_rule == cigen::gate::SkipRule::If {
        cigen::gate::SkipRule::If
    } else {
        cigen::gate::SkipRule::StandIn
    }
}

#[path = "gate_records.rs"]
mod records;

#[cfg(test)]
#[path = "gate_tests.rs"]
mod tests;
