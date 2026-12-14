//! A plan job that numbers two jobs the other way round from the jobs that read its outputs
//! (`build#0 docs#1` swapped to `build#1 docs#0`): a generator bug the index check
//! (`support/plan_indexes.rs`) catches. Run anyway, it can't record a wrong pass or skip a
//! changed job. Each job records under the hash it computed itself and warns that the plan
//! differed, and each job's lookup asks for the other job's hash under its own id, which
//! never hits, so both jobs run every time.

mod support;

use support::fixture_repo::FixtureRepo;
use support::plan_indexes::check;
use support::planner::{PLANNED, change, fixture, ran, run};
use support::skip::{WORKFLOW, push, simulator};

/// The plan job's `--github-job` keys for `build` and `docs`, swapped.
fn swap(repo: &FixtureRepo) -> String {
    let path = repo.path().join(WORKFLOW);
    let text = std::fs::read_to_string(&path).unwrap();
    let keys = support::planner_steps::plan_keys(&text);
    assert_eq!(keys.get("0").map(String::as_str), Some("build"), "{text}");
    assert_eq!(keys.get("1").map(String::as_str), Some("docs"), "{text}");
    let swapped = regex::Regex::new(r"(--github-job '?)(build|docs)#([01])\b")
        .unwrap()
        .replace_all(&text, |found: &regex::Captures| {
            let key = if &found[3] == "0" { 1 } else { 0 };
            format!("{}{}#{key}", &found[1], &found[2])
        })
        .into_owned();
    assert_eq!(swapped.matches("build#1").count(), 2, "{swapped}");
    assert_eq!(swapped.matches("docs#0").count(), 2, "{swapped}");
    std::fs::write(&path, &swapped).unwrap();
    swapped
}

/// `job`'s warning that its hash differs from the plan: (its own hash, the plan's).
fn mismatch(report: &cigen_mockci::RunReport, job: &str) -> (String, String) {
    let warned = format!("job `{job}` hashed to ");
    let log = report
        .job(job)
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .find(|log| log.contains(&warned))
        .unwrap_or_else(|| panic!("`{job}` didn't warn\n{report}"));
    let rest = &log[log.find(&warned).unwrap() + warned.len()..];
    let own = rest[..64].to_string();
    let planned = rest.split("the planner computed ").nth(1).unwrap()[..64].to_string();
    (own, planned)
}

/// The run passed: no job failed, and the gate succeeded (the jobs warn, so
/// `planner::green` won't do).
fn green(report: &cigen_mockci::RunReport) {
    for job in PLANNED {
        assert_ne!(
            report.job(job).result,
            cigen_mockci::Outcome::Failure,
            "{job}\n{report}"
        );
    }
    assert_eq!(
        report.job("cigen_gate").result,
        cigen_mockci::Outcome::Success,
        "{report}"
    );
}

#[test]
fn a_swapped_plan_records_only_each_jobs_own_hash_and_skips_nothing() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let swapped = swap(&repo);
    let error = check("swapped", &swapped).unwrap_err();
    assert!(error.contains("but `build` is Some(1)"), "{error}");

    let mut sim = simulator(&repo);
    let sha = repo.commit("swap the plan's keys");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    // Each job warns, under its own name, that the plan computed the other job's hash.
    let (build, build_planned) = mismatch(&first, "build");
    let (docs, docs_planned) = mismatch(&first, "docs");
    assert_eq!(build_planned, docs, "{first}");
    assert_eq!(docs_planned, build, "{first}");
    // The gate recorded each under its own hash, never the other's.
    for (job, own, other) in [("build", &build, &docs), ("docs", &docs, &build)] {
        assert!(
            sim.cached_copy(&format!("cigen/1/0/{job}/{own}"), 0)
                .is_ok(),
            "`{job}` has no pass under its own hash\n{first}"
        );
        assert!(
            sim.cached_copy(&format!("cigen/1/0/{job}/{other}"), 0)
                .is_err(),
            "`{job}` recorded under the other job's hash\n{first}"
        );
    }

    // Nothing changed: each swapped job's lookup asks for the other job's hash under its own id,
    // and misses. `test`, numbered alike everywhere, skips on its own pass.
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "docs"], "{again}");

    // A change to one job's input runs that job.
    let changed = run(
        &mut sim,
        &push(&change(&repo, "docs/build.sh", "echo docs two\n")),
    );
    green(&changed);
    assert!(ran(&changed).contains(&"docs"), "{changed}");
}
