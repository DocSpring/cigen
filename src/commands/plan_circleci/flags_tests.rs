//! Jobs waiting for a commit flag that isn't set (`--flags-dir`'s `off`) in CircleCI's continue
//! plan: they leave, the gate stops checking them, and a plan that can't leave them out
//! continues with every job, never fewer.
use super::{continue_config, plan_with_off};
use std::collections::BTreeSet;

const MAIN: &str = "version: 2.1\njobs:\n  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  \
    extra: { docker: [{ image: cimg/base:current }], steps: [{ run: make extra }] }\n  \
    report: { docker: [{ image: cimg/base:current }], steps: [{ run: make report }] }\n  \
    cigen_gate: { docker: [{ image: cimg/base:current }], environment: { CIGEN_GATE_JOBS: build extra report }, steps: [{ run: check }] }\n\
    workflows:\n  ci:\n    jobs: [build, { extra: { requires: [build] } }, { report: { requires: [extra] } }, { cigen_gate: { requires: [build, extra, report] } }]\n";

fn names(list: &[&str]) -> BTreeSet<String> {
    list.iter().map(|name| name.to_string()).collect()
}

#[test]
fn an_off_job_leaves_and_the_gate_stops_checking_it() {
    let planned = plan_with_off(
        MAIN,
        &BTreeSet::new(),
        &names(&["extra", "report"]),
        &Default::default(),
        &BTreeSet::new(),
    )
    .unwrap();
    assert_eq!(planned.off, names(&["extra", "report"]));
    assert!(planned.skipped.is_empty());
    let root: serde_yaml::Value = serde_yaml::from_str(&planned.text).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    assert_eq!(jobs.len(), 2, "{}", planned.text);
    let gate = &root["jobs"]["cigen_gate"]["environment"]["CIGEN_GATE_JOBS"];
    assert_eq!(gate.as_str(), Some("build"), "{}", planned.text);
}

/// `report` stays (its flag is set) but requires `extra`, which is off: generation refuses this,
/// so the plan does too, and the pipeline continues with every job.
#[test]
fn a_plan_that_cant_leave_an_off_job_out_runs_every_job() {
    let error = plan_with_off(
        MAIN,
        &BTreeSet::new(),
        &names(&["extra"]),
        &Default::default(),
        &BTreeSet::new(),
    )
    .unwrap_err();
    assert!(
        error
            .to_string()
            .contains("`extra` waits for a commit flag"),
        "{error}"
    );

    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.yml");
    std::fs::write(&main, MAIN).unwrap();
    let flags = dir.path().join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(flags.join("off"), "extra\n").unwrap();
    let output = dir.path().join("planned.yml");
    continue_config(
        &main,
        &dir.path().join("passed"),
        None,
        Some(&flags),
        &[],
        &output,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&output).unwrap(), MAIN);
}
