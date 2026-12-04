//! The `cigen_gate` job: the workflow's one required check. It runs whatever happened
//! (`always()`), records a pass for each planned job that succeeded, and fails unless every job's
//! result is `success` or `skipped`, so failed, cancelled and missing results all fail it.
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
    let report: String = planning
        .jobs
        .iter()
        .map(|job| format!("echo '{id}: ${{{{ needs.{id}.result }}}}'\n", id = job.id))
        .collect();
    let mut check = Mapping::new();
    check.insert(
        "name".into(),
        "Fail unless every job passed or was skipped".into(),
    );
    check.insert(
        "if".into(),
        Value::String(format!("${{{{ !({}) }}}}", passed.join(" && "))),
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
