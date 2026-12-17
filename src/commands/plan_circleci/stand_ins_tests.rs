//! Stand-ins in CircleCI's continue plan (#573): the plan adds `cigen_skipped_<job>` in the
//! place of a job it skips on its pass, moves the jobs that still require the job onto it, and
//! puts it in the gate. A job that runs, or one left out for another reason, gets none.
use super::{plan, plan_with_off};
use std::collections::{BTreeMap, BTreeSet};

/// `visual` has a stand-in and is in `finish`'s `after`; `build` has none.
const MAIN: &str = "version: 2.1\njobs:\n  \
    visual: { docker: [{ image: cimg/base:current }], steps: [{ run: make visual }] }\n  \
    cigen_skipped_visual: { docker: [{ image: cimg/base:current }], steps: [{ run: echo skipped }] }\n  \
    build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n  \
    finish: { docker: [{ image: cimg/base:current }], steps: [{ run: make finish }] }\n  \
    cigen_gate: { docker: [{ image: cimg/base:current }], environment: { CIGEN_GATE_JOBS: visual build finish }, steps: [{ attach_workspace: { at: /tmp/cigen/gate } }, { run: check }] }\n\
    workflows:\n  ci:\n    jobs:\n      - visual: { context: [review-service], filters: { branches: { ignore: [gh-pages] } } }\n      - build\n      \
    - finish: { requires: [visual, build] }\n      \
    - cigen_gate: { requires: [{ visual: terminal }, { build: terminal }, { finish: terminal }] }\n";

fn after() -> BTreeSet<(String, String)> {
    [("finish".to_string(), "visual".to_string())].into()
}

fn passed(jobs: &[&str]) -> BTreeSet<String> {
    jobs.iter().map(|job| job.to_string()).collect()
}

fn entries(text: &str) -> Vec<serde_yaml::Value> {
    let root: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
    root["workflows"]["ci"]["jobs"]
        .as_sequence()
        .unwrap()
        .clone()
}

fn entry(text: &str, job: &str) -> Option<serde_yaml::Value> {
    entries(text).into_iter().find_map(|entry| match &entry {
        serde_yaml::Value::String(name) if name == job => Some(serde_yaml::Value::Null),
        _ => entry.get(job).cloned(),
    })
}

fn gate_jobs(text: &str) -> String {
    let root: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
    root["jobs"]["cigen_gate"]["environment"]["CIGEN_GATE_JOBS"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn a_skipped_job_with_a_stand_in_is_replaced_by_it() {
    let planned = plan(MAIN, &passed(&["visual"]), &Default::default(), &after()).unwrap();
    let text = &planned.text;
    assert!(entry(text, "visual").is_none(), "{text}");
    let stand_in = entry(text, "cigen_skipped_visual").unwrap_or_else(|| panic!("{text}"));
    assert_eq!(stand_in["context"][0], "review-service", "{text}");
    assert_eq!(
        stand_in["filters"]["branches"]["ignore"][0], "gh-pages",
        "{text}"
    );
    assert!(stand_in.get("requires").is_none(), "{text}");
    // `finish` waits for the stand-in in the job's place.
    let finish = entry(text, "finish").unwrap();
    let requires: Vec<&str> = finish["requires"]
        .as_sequence()
        .unwrap()
        .iter()
        .map(|r| r.as_str().unwrap())
        .collect();
    assert!(requires.contains(&"cigen_skipped_visual"), "{text}");
    assert!(!requires.contains(&"visual"), "{text}");
    // The gate waits for it whatever its result, and checks its marker.
    let gate = entry(text, "cigen_gate").unwrap();
    assert!(
        gate["requires"]
            .as_sequence()
            .unwrap()
            .iter()
            .any(|r| r.get("cigen_skipped_visual").and_then(|s| s.as_str()) == Some("terminal")),
        "{text}"
    );
    let listed = gate_jobs(text);
    assert!(
        listed.split(' ').any(|job| job == "cigen_skipped_visual"),
        "{listed}"
    );
    assert!(!listed.split(' ').any(|job| job == "visual"), "{listed}");
}

#[test]
fn a_job_that_runs_gets_no_stand_in() {
    // `finish` skips, so the plan has a skipped job, but `visual` runs.
    let planned = plan(MAIN, &passed(&["finish"]), &Default::default(), &after()).unwrap();
    assert!(planned.skipped.contains("finish"), "{}", planned.text);
    assert!(entry(&planned.text, "visual").is_some(), "{}", planned.text);
    assert!(
        entry(&planned.text, "cigen_skipped_visual").is_none(),
        "{}",
        planned.text
    );
    assert!(!gate_jobs(&planned.text).contains("cigen_skipped_visual"));
}

#[test]
fn a_job_left_out_for_another_reason_gets_no_stand_in() {
    let off: BTreeSet<String> = passed(&["visual"]);
    let edges = after().into_iter().map(|edge| (edge, "--after")).collect();
    let planned = plan_with_off(
        MAIN,
        &BTreeSet::new(),
        &off,
        &Default::default(),
        &edges,
        &BTreeMap::new(),
    )
    .unwrap();
    assert!(entry(&planned.text, "visual").is_none(), "{}", planned.text);
    assert!(
        entry(&planned.text, "cigen_skipped_visual").is_none(),
        "{}",
        planned.text
    );
}

#[test]
fn a_skipped_job_without_a_stand_in_just_leaves() {
    let planned = plan(
        MAIN,
        &passed(&["build", "visual"]),
        &Default::default(),
        &after(),
    )
    .unwrap();
    // `finish` requires `build`, so `build` stays; `visual` is replaced.
    assert!(entry(&planned.text, "build").is_some(), "{}", planned.text);
    assert!(
        entry(&planned.text, "cigen_skipped_build").is_none(),
        "{}",
        planned.text
    );
    assert!(
        entry(&planned.text, "cigen_skipped_visual").is_some(),
        "{}",
        planned.text
    );
}

#[test]
fn a_skipped_entry_named_apart_from_its_job_is_refused() {
    let renamed = MAIN
        .replace(
            "      - visual: { context: [review-service],",
            "      - visual: { name: visual-chrome, context: [review-service],",
        )
        .replace(
            "requires: [visual, build]",
            "requires: [visual-chrome, build]",
        )
        .replace("{ visual: terminal }", "{ visual-chrome: terminal }");
    assert_ne!(renamed, MAIN);
    let after: BTreeSet<(String, String)> =
        [("finish".to_string(), "visual-chrome".to_string())].into();
    let error = plan(
        &renamed,
        &passed(&["visual-chrome"]),
        &Default::default(),
        &after,
    )
    .unwrap_err()
    .to_string();
    assert!(
        error.contains("entry `visual-chrome` of job `visual`"),
        "{error}"
    );
}
