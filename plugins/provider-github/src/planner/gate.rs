//! The `cigen_gate` job: the workflow's one required check. It runs whatever happened
//! (`always()`), records a pass for each planned job that succeeded, and fails unless every job's
//! result is `success` or `skipped`, so failed, cancelled and missing results all fail it. It also
//! fails whenever the run was cancelled: jobs a cancel stopped before they started may report
//! `skipped`, and a cancelled run must never show a green required check. The `cancelled()` also
//! keeps the step from GitHub's implicit `success()`, which is false in a cancelled run and would
//! skip it.
use super::{HASH_OUTPUT, Planning, marker_path, pass_key};
use cigen::github_events::recording_event;
use serde_yaml::{Mapping, Value};

pub(super) fn render(planning: &Planning) -> Mapping {
    let mut steps = Vec::new();
    for name in planning.planned.keys() {
        let hash = format!("needs.{name}.outputs.{HASH_OUTPUT}");
        // Only a job that passed, and only under a trigger that runs its own ref's code.
        let records = format!(
            "needs.{name}.result == 'success' && {hash} != '' && {}",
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

    let passed: Vec<String> = planning
        .jobs
        .iter()
        .map(|job| {
            let id = &job.id;
            format!("(needs.{id}.result == 'success' || needs.{id}.result == 'skipped')")
        })
        .collect();
    let mut report = String::from("echo 'run cancelled: ${{ cancelled() }}'\n");
    for job in planning.jobs {
        report.push_str(&format!(
            "echo '{id}: ${{{{ needs.{id}.result }}}}'\n",
            id = job.id
        ));
    }
    let mut check = Mapping::new();
    check.insert(
        "name".into(),
        "Fail if the run was cancelled, or unless every job passed or was skipped".into(),
    );
    check.insert(
        "if".into(),
        Value::String(format!(
            "${{{{ cancelled() || !({}) }}}}",
            passed.join(" && ")
        )),
    );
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
    fn the_gate_fails_on_a_cancelled_run_and_on_any_result_but_success_or_skipped() {
        let jobs = [job("build"), job("test")];
        let planning = Planning::new(&jobs, None).unwrap().unwrap();
        let gate = planning.gate_job();
        assert_eq!(gate["if"], Value::from("${{ always() }}"));
        let check = gate["steps"].as_sequence().unwrap().last().unwrap().clone();
        assert_eq!(
            check["if"],
            Value::from(
                "${{ cancelled() || !((needs.build.result == 'success' || needs.build.result == 'skipped') \
                 && (needs.test.result == 'success' || needs.test.result == 'skipped')) }}"
            )
        );
        assert!(
            check["run"]
                .as_str()
                .unwrap()
                .starts_with("echo 'run cancelled: ${{ cancelled() }}'\n"),
            "{check:?}"
        );
    }
}
