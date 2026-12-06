//! The `cigen_gate` job: the workflow's one required check. It needs every job and runs whatever
//! happened (`always()`). It records a pass for each planned job that passed (in the GitHub
//! Actions cache, or with `cigen record` in the config's `pass_store`), and fails when any job
//! failed or was cancelled. Recording never decides the check: a record that fails is a warning,
//! and the check step after it judges the jobs alone.
//!
//! What GitHub does when a run is cancelled (MOCK_CI.md cites the run): a running job ends
//! `cancelled`, and every job that hadn't started and has no `always()` or `cancelled()` in its
//! `if` ends `cancelled` too, not `skipped`, so the gate sees `cancelled` in `needs`. The gate
//! itself starts afterwards, and in its steps `cancelled()` is false, so the check can't rely
//! on it; it's there for a cancel that arrives while the gate runs. `cigen_plan` isn't one of
//! the gate's needs: a planner that fails or times out runs every job, and the gate judges them.
//!
//! A planned job's `skipped` passes: the plan skipped it, or its own `if` was false. A job
//! whose need failed is skipped too, but then that need's failure fails the gate.
use super::plan_job::{install_steps, store_permissions};
use super::{
    HASH_OUTPUT, PASSED, PLAN_JOB, Planning, UNPLANNED, marker_path, pass_key, shell_quote,
};
use crate::context::{Context, PassStore};
use anyhow::Result;
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

/// The condition of the step that fails the gate. Its size doesn't grow with the workflow.
const FAILS: &str = "${{ cancelled() || contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}";

pub(super) fn render(planning: &Planning, context: &Context) -> Result<Mapping> {
    let mut steps = vec![Value::Mapping(unplanned_step())];
    steps.extend(match &context.pass_store {
        Some(store) => store_steps(planning, context, store)?,
        None => cache_steps(planning),
    });
    steps.push(Value::Mapping(check_step(planning)));

    let mut job = Mapping::new();
    job.insert(
        "needs".into(),
        Value::Sequence(
            planning
                .jobs
                .iter()
                .map(|job| job.id.clone().into())
                .collect(),
        ),
    );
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

/// Installs cigen and records every planned job that passed with one `cigen record`, only under
/// a trigger that runs its own ref's code (with a bucket, only a push to a trusted branch: the
/// run that holds the write key). A job that didn't pass gets an empty hash, which
/// `cigen record` skips. `continue-on-error`, so even a broken install never fails the gate.
fn store_steps(planning: &Planning, context: &Context, store: &PassStore) -> Result<Vec<Value>> {
    let condition = match &store.s3 {
        Some(s3) => format!("${{{{ {} }}}}", s3.trusted_push()),
        None => recording_event(),
    };
    let mut steps = Vec::new();
    // No checkout here, so no shared script: the gate installs from the inline one.
    for step in install_steps(planning, context, crate::scripts::StepScripts::Inline)? {
        let Value::Mapping(mut step) = step else {
            continue;
        };
        step.insert("if".into(), Value::String(condition.clone()));
        step.insert("continue-on-error".into(), Value::Bool(true));
        steps.push(Value::Mapping(step));
    }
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
    Ok(steps)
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

/// Fails the gate when any job failed or was cancelled. No `cancelled()` in `run:`: GitHub allows
/// status functions only in `if:`, and rejects the workflow file for one in `run:`.
fn check_step(planning: &Planning) -> Mapping {
    let mut report = String::new();
    for job in planning.jobs {
        report.push_str(&format!(
            "echo '{id}: ${{{{ needs.{id}.result }}}}'\n",
            id = job.id
        ));
    }
    let mut check = Mapping::new();
    check.insert(
        "name".into(),
        "Fail if any job failed or was cancelled".into(),
    );
    check.insert("if".into(), Value::String(FAILS.into()));
    check.insert("run".into(), Value::String(format!("{report}exit 1\n")));
    check
}

#[cfg(test)]
mod tests {
    use super::super::Planning;
    use crate::context::{Context, Install, PassStore};
    use cigen::plugin::protocol::JobDefinition;
    use serde_yaml::{Mapping, Value};
    use std::collections::BTreeMap;

    fn context(pass_store: Option<PassStore>) -> Context<'static> {
        static COMMANDS: BTreeMap<String, cigen::plugin::protocol::CommandDefinition> =
            BTreeMap::new();
        Context {
            commands: &COMMANDS,
            services: Mapping::new(),
            workflow_defaults: Mapping::new(),
            config_flag: String::new(),
            install: Install::Release {
                version: "0.2.0".into(),
            },
            workflow_working_directory: false,
            pass_store,
            planner_runners: BTreeMap::new(),
        }
    }

    fn job(id: &str) -> JobDefinition {
        JobDefinition {
            id: id.into(),
            config_id: id.into(),
            skip_mode: "planner".into(),
            skip_flow: true,
            ..JobDefinition::default()
        }
    }

    #[test]
    fn the_gate_fails_on_any_failed_or_cancelled_job() {
        let jobs = [job("build"), job("test")];
        let planning = Planning::new(&jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        let gate = planning.gate_job(&context(None)).unwrap();
        assert_eq!(gate["if"], Value::from("${{ always() }}"));
        assert_eq!(
            gate["needs"],
            Value::Sequence(vec!["build".into(), "test".into()])
        );
        let check = gate["steps"].as_sequence().unwrap().last().unwrap().clone();
        assert_eq!(
            check["if"],
            Value::from(
                "${{ cancelled() || contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}"
            )
        );
        // GitHub rejects the workflow file for a status function outside `if:`.
        assert_eq!(
            check["run"].as_str().unwrap(),
            "echo 'build: ${{ needs.build.result }}'\necho 'test: ${{ needs.test.result }}'\nexit 1\n"
        );
        let warn = &gate["steps"][0];
        assert_eq!(
            warn["if"],
            Value::from("${{ contains(needs.*.outputs.cigen_unplanned, 'true') }}")
        );
        assert_eq!(warn["continue-on-error"], Value::Bool(true));
        assert!(
            warn["run"]
                .as_str()
                .unwrap()
                .starts_with("echo \"::warning title=Skipping was off::cigen_plan made no plan")
        );
        let record = &gate["steps"][1];
        assert_eq!(
            record["if"]
                .as_str()
                .unwrap()
                .split(" && ")
                .take(2)
                .collect::<Vec<_>>(),
            [
                "needs.build.result == 'success'",
                "needs.build.outputs.cigen_passed == 'true'"
            ]
        );
    }

    /// With a pass store, the gate installs cigen and records with one `cigen record`, each
    /// step `continue-on-error` and only under a recording event, before the check that alone
    /// fails it; it gets the OIDC token.
    #[test]
    fn with_a_pass_store_the_gate_records_through_cigen_and_never_fails_on_it() {
        let jobs = [job("build"), job("test")];
        let planning = Planning::new(&jobs, None, "cigen_gate".into())
            .unwrap()
            .unwrap();
        let store = PassStore {
            url: "https://store.example/cigen".into(),
            generation: 2,
            s3: None,
        };
        let gate = planning.gate_job(&context(Some(store))).unwrap();
        assert_eq!(gate["permissions"]["id-token"], Value::from("write"));
        let steps = gate["steps"].as_sequence().unwrap();
        let (check, before) = steps[1..].split_last().unwrap();
        assert_eq!(
            check["run"].as_str().unwrap().lines().last(),
            Some("exit 1")
        );
        for step in before {
            assert_eq!(step["continue-on-error"], Value::Bool(true), "{step:?}");
            assert!(
                step["if"].as_str().unwrap().contains("github.event_name"),
                "{step:?}"
            );
            assert!(
                step.get("uses")
                    .is_none_or(|uses| !uses.as_str().unwrap().contains("cache"))
            );
        }
        let record = before.last().unwrap();
        let script = record["run"].as_str().unwrap();
        assert!(
            script
                .starts_with("cigen record --store-url https://store.example/cigen --generation 2"),
            "{script}"
        );
        assert!(script.contains("--job \"test=$CIGEN_HASH_1\""), "{script}");
        assert_eq!(
            record["env"]["CIGEN_HASH_0"],
            Value::from(
                "${{ needs.build.result == 'success' && needs.build.outputs.cigen_passed == 'true' && needs.build.outputs.cigen_hash != '' && needs.build.outputs.cigen_hash || '' }}"
            )
        );
    }
}
