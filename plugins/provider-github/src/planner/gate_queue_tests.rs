//! The gate under a merge queue with the Actions cache (#490): each record step lists its own job
//! in the merge group's passes, and its save asks whether that record step succeeded, so no job's
//! condition is written twice.

use super::super::Planning;
use super::tests::{context, job, named, steps};
use serde_yaml::Value;

#[test]
fn each_record_step_lists_its_job_and_its_save_follows_it() {
    let jobs = [job("build"), job("test")];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let mut queue = context(None);
    queue.merge_queue = true;
    let gate = planning.gate_job(&queue).unwrap();

    let script = named(&gate, "Write the record script")["run"]
        .as_str()
        .unwrap();
    assert!(
        script.contains(": > \"${RUNNER_TEMP}/cigen-passes/passes\"\ncat > "),
        "the list starts empty before any record: {script}"
    );
    assert!(
        script.contains(
            "if [ \"${2:-}\" = hand ] && [ \"${GITHUB_EVENT_NAME:-}\" = merge_group ]; then printf '%s %s\\n' \"$1\" \"$JOB_HASH\" >> \"${RUNNER_TEMP}/cigen-passes/passes\"; fi\nCIGEN_RECORD\n"
        ),
        "{script}"
    );
    for name in ["build", "test"] {
        let record = named(&gate, &format!("Record {name}"));
        assert_eq!(record["id"], Value::from(format!("cigen_record_{name}")));
        assert_eq!(
            record["run"],
            Value::from(format!(
                "sh \"${{RUNNER_TEMP:-/tmp}}/cigen/record.sh\" {name} hand\n"
            ))
        );
        assert_eq!(
            named(&gate, &format!("Save {name}"))["if"],
            Value::from(format!(
                "env.ACT != 'true' && steps.cigen_record_{name}.outcome == 'success'"
            ))
        );
    }
    assert!(
        steps(&gate)
            .iter()
            .all(|step| step["name"] != "List the jobs that passed"),
        "{gate:?}"
    );
    named(&gate, "Hand the passes to the default branch");

    // Without a queue: no id, the save repeats the record's condition, no list.
    let gate = planning.gate_job(&context(None)).unwrap();
    assert!(named(&gate, "Record build").get("id").is_none());
    let script = named(&gate, "Write the record script")["run"]
        .as_str()
        .unwrap();
    assert!(!script.contains("cigen-passes"), "{script}");
}

/// With a pass store the record step runs `cigen record` once (and with a bucket only on a
/// trusted push, never in a merge group), so a step of its own lists the jobs that passed.
#[test]
fn with_a_pass_store_a_step_lists_the_jobs_that_passed() {
    let jobs = [job("build")];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let mut queue = context(Some(crate::context::PassStore {
        url: "https://store.example/cigen".into(),
        generation: 2,
        s3: None,
    }));
    queue.merge_queue = true;
    let gate = planning.gate_job(&queue).unwrap();
    let list = named(&gate, "List the jobs that passed");
    assert!(
        list["run"].as_str().unwrap().contains("\"$CIGEN_PASS_0\""),
        "{list:?}"
    );
    named(&gate, "Hand the passes to the default branch");
}

/// A job that reads the event or the ref isn't handed on (`main` runs it): its record step
/// records `main`'s pass as before but leaves it out of the merge group's passes.
#[test]
fn a_job_that_reads_the_event_records_but_isnt_listed() {
    let mut publish = job("publish");
    publish.extra.insert(
        "if".into(),
        "github.ref == 'refs/heads/main' || github.event_name == 'merge_group'".into(),
    );
    let jobs = [job("build"), publish];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let mut queue = context(None);
    queue.merge_queue = true;
    let gate = planning.gate_job(&queue).unwrap();
    assert_eq!(
        named(&gate, "Record publish")["run"],
        Value::from("sh \"${RUNNER_TEMP:-/tmp}/cigen/record.sh\" publish\n")
    );
    assert_eq!(
        named(&gate, "Record build")["run"],
        Value::from("sh \"${RUNNER_TEMP:-/tmp}/cigen/record.sh\" build hand\n")
    );
}
