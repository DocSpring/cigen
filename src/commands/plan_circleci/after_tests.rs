//! `after` edges in CircleCI's continue plan: a passed job in a running job's `after` leaves,
//! but an approval there stays, so the job never runs unapproved (the #226 review's probe).
use super::plan;
use std::collections::BTreeSet;

const MAIN: &str = "version: 2.1\njobs:\n  smoke: { docker: [{ image: cimg/base:current }], steps: [{ run: make smoke }] }\n  \
    deploy: { docker: [{ image: cimg/base:current }], steps: [{ run: make deploy }] }\n  \
    build: { docker: [{ image: cimg/base:current }], steps: [{ run: make }] }\n\
    workflows:\n  ci:\n    jobs: [build, { hold: { type: approval } }, { smoke: { requires: [hold] } }, { deploy: { requires: [hold, build] } }]\n";

fn requires(text: &str, job: &str) -> Vec<String> {
    let root: serde_yaml::Value = serde_yaml::from_str(text).unwrap();
    let jobs = root["workflows"]["ci"]["jobs"].as_sequence().unwrap();
    let entry = jobs
        .iter()
        .find_map(|entry| entry.get(job))
        .unwrap_or_else(|| panic!("no `{job}`\n{text}"));
    entry["requires"]
        .as_sequence()
        .map(|list| {
            list.iter()
                .map(|r| r.as_str().unwrap().to_string())
                .collect()
        })
        .unwrap_or_default()
}

fn after(edges: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    edges
        .iter()
        .map(|(job, after)| (job.to_string(), after.to_string()))
        .collect()
}

#[test]
fn an_approval_in_a_running_jobs_after_stays() {
    let passed: BTreeSet<String> = ["smoke".to_string()].into();
    let planned = plan(
        MAIN,
        &passed,
        &Default::default(),
        &after(&[("deploy", "hold")]),
    )
    .unwrap();
    assert!(planned.dropped_approvals.is_empty(), "{}", planned.text);
    assert_eq!(requires(&planned.text, "deploy"), ["hold", "build"]);
}

#[test]
fn a_passed_job_in_a_running_jobs_after_leaves() {
    let passed: BTreeSet<String> = ["build".to_string()].into();
    let planned = plan(
        MAIN,
        &passed,
        &Default::default(),
        &after(&[("deploy", "build")]),
    )
    .unwrap();
    assert!(planned.skipped.contains("build"), "{}", planned.text);
    assert_eq!(requires(&planned.text, "deploy"), ["hold"]);
    // Without `after`, deploy keeps it.
    let planned = plan(MAIN, &passed, &Default::default(), &after(&[])).unwrap();
    assert!(!planned.skipped.contains("build"), "{}", planned.text);
}
