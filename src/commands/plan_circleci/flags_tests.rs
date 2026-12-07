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

/// `MAIN` without its flag-gated jobs, `extra` and `report`: the `ungated.yml` generation writes
/// beside it.
const UNGATED: &str = "version: 2.1\njobs:\n  build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  \
    cigen_gate: { docker: [{ image: cimg/base:current }], environment: { CIGEN_GATE_JOBS: build }, steps: [{ run: check }] }\n\
    workflows:\n  ci:\n    jobs: [build, { cigen_gate: { requires: [build] } }]\n";

/// Plans `MAIN` (with `ungated.yml` beside it when `ungated`) with `off`, returning the result
/// and what it wrote, if anything.
fn continue_with(off: &str, ungated: bool) -> (anyhow::Result<()>, Option<String>) {
    let dir = tempfile::tempdir().unwrap();
    let main = dir.path().join("main.yml");
    std::fs::write(&main, MAIN).unwrap();
    if ungated {
        std::fs::write(dir.path().join("ungated.yml"), UNGATED).unwrap();
    }
    let flags = dir.path().join("flags");
    std::fs::create_dir_all(&flags).unwrap();
    std::fs::write(flags.join("off"), off).unwrap();
    let output = dir.path().join("planned.yml");
    let result = continue_config(
        &main,
        &dir.path().join("passed"),
        None,
        Some(&flags),
        &[],
        &output,
    );
    (result, std::fs::read_to_string(&output).ok())
}

#[test]
fn the_gated_jobs_leave_when_their_flags_arent_set() {
    let (result, written) = continue_with("extra\nreport\n", true);
    result.unwrap();
    let written = written.unwrap();
    let root: serde_yaml::Value = serde_yaml::from_str(&written).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    assert_eq!(jobs.len(), 2, "build and the gate stay\n{written}");
}

/// `report` stays (its flag is set) but requires `extra`, which is off: generation refuses this,
/// so the plan does too. With gated jobs, continuing with `main.yml` would run them all, so it
/// fails and writes nothing: the setup job continues with `ungated.yml`.
#[test]
fn a_plan_that_cant_leave_an_off_job_out_fails() {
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
    let (result, written) = continue_with("extra\n", true);
    let error = result.unwrap_err();
    assert!(
        format!("{error:#}").contains("no job waiting for a commit flag may run"),
        "{error:#}"
    );
    assert_eq!(written, None);
}

/// `off` may name only the gated jobs, those `main.yml` has and `ungated.yml` hasn't: anything
/// else means it was written for another config.
#[test]
fn off_may_name_only_gated_jobs() {
    let (result, written) = continue_with("build\n", true);
    let error = format!("{:#}", result.unwrap_err());
    assert!(
        error.contains("names build, which doesn't wait for a commit flag"),
        "{error}"
    );
    assert_eq!(written, None);
    // Without `ungated.yml` no job is gated, so any `off` is refused, and every job runs.
    let (result, written) = continue_with("extra\nreport\n", false);
    result.unwrap();
    assert_eq!(written.as_deref(), Some(MAIN));
}
