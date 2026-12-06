//! `after` edges in CircleCI's continue plan: a passed job in a running job's `after` leaves,
//! but an approval there, or upstream of it, stays, so the job never runs unapproved (the #226
//! reviews' probes).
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

/// The #226 r3 review's p01: a config `cigen generate` refuses (`after_approval`), handed to the
/// plan anyway (stale, or edited by hand). `hold` is upstream of `migrate`, which is in
/// `deploy`'s `after`: with `migrate` and `smoke` passed, `hold` stays and `deploy` requires it.
const UPSTREAM: &str = "version: 2.1\njobs:\n  smoke: { docker: [{ image: cimg/base:current }], steps: [{ run: make smoke }] }\n  \
    gate: { docker: [{ image: cimg/base:current }], steps: [{ run: make gate }] }\n  \
    migrate: { docker: [{ image: cimg/base:current }], steps: [{ run: make migrate }] }\n  \
    deploy: { docker: [{ image: cimg/base:current }], steps: [{ run: make deploy }] }\n\
    workflows:\n  ci:\n    jobs: [{ deploy: { requires: [migrate] } }, { hold: { type: approval } }, { gate: { requires: [hold] } }, \
    { migrate: { requires: [MIGRATE_NEEDS] } }, { smoke: { requires: [hold] } }]\n";

#[test]
fn an_approval_upstream_of_a_leaving_after_job_stays_and_is_required() {
    for migrate_needs in ["hold", "gate"] {
        let text = UPSTREAM.replace("MIGRATE_NEEDS", migrate_needs);
        let passed: BTreeSet<String> = ["migrate", "smoke", "gate"]
            .into_iter()
            .map(String::from)
            .collect();
        let planned = plan(
            &text,
            &passed,
            &Default::default(),
            &after(&[("deploy", "migrate")]),
        )
        .unwrap();
        assert!(planned.skipped.contains("migrate"), "{}", planned.text);
        assert!(
            planned.dropped_approvals.is_empty(),
            "{migrate_needs}: {}",
            planned.text
        );
        assert_eq!(
            requires(&planned.text, "deploy"),
            ["hold"],
            "{migrate_needs}"
        );
        assert!(planned.text.contains("\"hold\": {"), "{}", planned.text);
    }
}

/// Through a chain of `after` edges too, and an approval nothing staying reaches still leaves.
#[test]
fn an_approval_behind_a_chain_of_after_edges_stays_and_one_nothing_reaches_leaves() {
    let text = "version: 2.1\njobs:\n  a: { docker: [{ image: cimg/base:current }], steps: [{ run: a }] }\n  \
        b: { docker: [{ image: cimg/base:current }], steps: [{ run: b }] }\n  \
        c: { docker: [{ image: cimg/base:current }], steps: [{ run: c }] }\n  \
        lint: { docker: [{ image: cimg/base:current }], steps: [{ run: lint }] }\n\
        workflows:\n  ci:\n    jobs: [lint, { hold: { type: approval } }, { a: { requires: [hold] } }, { b: { requires: [a] } }, \
        { c: { requires: [b] } }]\n";
    let passed: BTreeSet<String> = ["a", "b"].into_iter().map(String::from).collect();
    let planned = plan(
        text,
        &passed,
        &Default::default(),
        &after(&[("c", "b"), ("b", "a")]),
    )
    .unwrap();
    assert_eq!(requires(&planned.text, "c"), ["hold"], "{}", planned.text);
    // `c` passed too: nothing that stays is behind `hold`, so it goes with the rest.
    let passed: BTreeSet<String> = ["a", "b", "c"].into_iter().map(String::from).collect();
    let all = plan(text, &passed, &Default::default(), &after(&[])).unwrap();
    assert!(all.dropped_approvals.contains("hold"), "{}", all.text);
}

/// The #226 r4 review's p01: `hold` <- `k` <- `m` <- `s`, `s` with `m` in its `after`, `m`
/// passed and `k` not. `k` stays and waits on `hold`, but `s` no longer waits on `k`: it
/// requires `hold` itself.
#[test]
fn an_approval_behind_a_staying_job_is_still_required() {
    let text = "version: 2.1\njobs:\n  k: { docker: [{ image: cimg/base:current }], steps: [{ run: k }] }\n  \
        m: { docker: [{ image: cimg/base:current }], steps: [{ run: m }] }\n  \
        s: { docker: [{ image: cimg/base:current }], steps: [{ run: s }] }\n\
        workflows:\n  ci:\n    jobs: [{ hold: { type: approval } }, { k: { requires: [hold] } }, { m: { requires: [k] } }, \
        { s: { requires: [m] } }]\n";
    let passed: BTreeSet<String> = ["m".to_string()].into();
    let planned = plan(text, &passed, &Default::default(), &after(&[("s", "m")])).unwrap();
    assert!(planned.skipped.contains("m"), "{}", planned.text);
    assert_eq!(requires(&planned.text, "s"), ["hold"], "{}", planned.text);
    assert_eq!(requires(&planned.text, "k"), ["hold"], "{}", planned.text);
}
