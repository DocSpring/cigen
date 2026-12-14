//! The planner and the gate for a job that saves its own record (`restore.rs`).
use super::super::super::Planning;
use super::{context, job, named, steps};
use serde_yaml::Value;

/// A job that saves its outputs as its own pass record (`restore.rs`) gets no record from the
/// gate: a bare pass key with no outputs would let a dependent that needs them pass on nothing.
#[test]
fn the_gate_leaves_out_a_job_that_saves_its_own_record() {
    let mut build = job("build");
    build.artifacts = vec!["dist".into()];
    let jobs = [build, job("test")];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    assert!(planning.saves_own_record("build"));
    let gate = planning.gate_job(&context(None)).unwrap();
    let names: Vec<&str> = steps(&gate)
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect();
    assert!(names.contains(&"Save test"), "{names:?}");
    assert!(
        !names.iter().any(|name| name.ends_with(" build")),
        "{names:?}"
    );
    let record = named(&gate, "Record the jobs that passed");
    let script = record["run"].as_str().unwrap();
    assert!(script.contains(" record test "), "{script}");
    assert!(!script.contains(" record build "), "{script}");
}

/// The planner looks a job that saves its own record up by its entries' prefix, with the tar's
/// path (the entry's version), counts any match as a hit, hands on the key it matched, and
/// passes the restored edge.
#[test]
fn the_planner_looks_an_own_record_job_up_by_prefix_and_hands_on_the_match() {
    let mut build = job("build");
    build.artifacts = vec!["dist".into()];
    let mut test = job("test");
    test.needs = vec!["build".into()];
    test.restores = vec!["build".into()];
    let jobs = [build, test];
    let planning = Planning::new(&jobs, None, "cigen_gate".into())
        .unwrap()
        .unwrap();
    let plan = planning.plan_job(&context(None)).unwrap();
    let lookup = named(&plan, "Look up build");
    // Under its id, read by its key (`build` is the plan's job 0).
    let prefix = "cigen/1/0/build/${{ steps.hashes.outputs.hash_0 }}/";
    assert_eq!(lookup["with"]["key"], Value::from(prefix));
    assert_eq!(lookup["with"]["restore-keys"], Value::from(prefix));
    assert_eq!(
        lookup["with"]["path"],
        Value::from("~/.cache/cigen/outputs/build.tar")
    );
    assert_eq!(lookup["with"]["lookup-only"], Value::Bool(true));
    // `test` keeps the bare key, as the gate records it.
    let other = named(&plan, "Look up test");
    assert_eq!(
        other["with"]["key"],
        Value::from("cigen/1/0/test/${{ steps.hashes.outputs.hash_1 }}")
    );
    assert_eq!(
        plan["outputs"]["matched_0"],
        Value::from("${{ steps.lookup_0.outputs.cache-matched-key }}")
    );
    assert!(plan["outputs"].get("matched_1").is_none());
    let decide_step = named(&plan, "Plan the jobs");
    let decide = decide_step["run"].as_str().unwrap();
    // `build` is the first planned job: its lookup reaches the script through `env` (#584).
    assert!(
        decide.contains("--hit \"build=$CIGEN_PLANNED_0\""),
        "{decide}"
    );
    assert_eq!(
        decide_step["env"]["CIGEN_PLANNED_0"],
        Value::from("${{ steps.lookup_0.outputs.cache-matched-key != '' }}")
    );
    assert!(decide.contains("--restores test=build"), "{decide}");
}
