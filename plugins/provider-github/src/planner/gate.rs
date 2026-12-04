//! The `cigen_gate` job: the workflow's one required check. It needs every job and runs whatever
//! happened (`always()`). It records a pass for each planned job that passed, and fails when any
//! job failed or was cancelled.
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
use super::{HASH_OUTPUT, PASSED, Planning, marker_path, pass_key};
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

/// The condition of the step that fails the gate. Its size doesn't grow with the workflow.
const FAILS: &str = "${{ cancelled() || contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}";

pub(super) fn render(planning: &Planning) -> Mapping {
    let mut steps = Vec::new();
    for name in planning.planned.keys() {
        let hash = format!("needs.{name}.outputs.{HASH_OUTPUT}");
        // Only a job that passed (every step succeeded, so not a failure hidden by job-level
        // `continue-on-error`), and only under a trigger that runs its own ref's code.
        let records = format!(
            "needs.{name}.result == 'success' && needs.{name}.outputs.{PASSED} == 'true' && {hash} != '' && {}",
            recording_event()
        );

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

    // No `cancelled()` here: GitHub allows status functions only in `if:`, and rejects the
    // workflow file for one in `run:`.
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
    steps.push(Value::Mapping(check));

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
    job.insert("runs-on".into(), "ubuntu-latest".into());
    job.insert("steps".into(), Value::Sequence(steps));
    job
}

#[cfg(test)]
mod tests {
    use super::super::Planning;
    use cigen::plugin::protocol::JobDefinition;
    use serde_yaml::Value;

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
        let gate = planning.gate_job();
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
        let record = &gate["steps"][0];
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
}
