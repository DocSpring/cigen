//! Cancelling a `skip: planner` run in mockci (`Simulator::cancel_during`, which replays what
//! GitHub does: MOCK_CI.md), with the Actions cache and with `pass_store:`. A cancel never makes
//! the gate green and never leaves a pass for a job that didn't finish: the next run, or "re-run
//! all jobs", runs whatever didn't pass and skips only what did.

use crate::support;

use cigen_mockci::{Check, Outcome, RunReport, Simulator};
use cigen_passstore::{PassStore, Scope};
use support::fixture_repo::FixtureRepo;
use support::pass_store::{jobs_in, setup};
use support::planner::{PLANNED, fixture, green, ran, run};
use support::skip::{WORKFLOW, push, simulator};

/// The two ways a planner keeps passes: the Actions cache, or the reference store.
enum Passes {
    Cache,
    Store(PassStore),
}

fn both() -> Vec<(FixtureRepo, Simulator, Passes)> {
    let repo = fixture();
    let sim = simulator(&repo);
    let (store_repo, store, store_sim) = setup();
    vec![
        (repo, sim, Passes::Cache),
        (store_repo, store_sim, Passes::Store(store)),
    ]
}

/// The jobs with a pass, if the store keeps them (the cache's markers show only in the next run).
fn stored(passes: &Passes) -> Option<Vec<String>> {
    match passes {
        Passes::Cache => None,
        Passes::Store(store) => Some(jobs_in(store, &Scope::Trusted)),
    }
}

/// The planned jobs that finished (`success`) in `report`, and those that didn't.
fn finished(report: &RunReport) -> (Vec<&'static str>, Vec<&'static str>) {
    PLANNED
        .into_iter()
        .partition(|job| report.job(job).result == Outcome::Success)
}

fn cancelled_run(sim: &mut Simulator, sha: &str, job: &str, step: &str) -> RunReport {
    sim.cancel_during(job, step);
    let report = sim.run(WORKFLOW, &push(sha)).expect("run the workflow");
    assert_eq!(report.conclusion, Outcome::Cancelled, "{report}");
    // The gate runs (`always()`), sees the cancel and fails: never a green required check.
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
    assert_eq!(report.checks().get("cigen_gate"), Check::Failure);
    report
}

#[test]
fn a_cancelled_planner_runs_no_job_and_leaves_no_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (repo, mut sim, passes) in both() {
        let sha = repo.commit("initial");
        let cancelled = cancelled_run(&mut sim, &sha, "cigen_plan", "Plan the jobs");
        for job in PLANNED {
            let job = cancelled.job(job);
            assert_eq!(job.result, Outcome::Cancelled, "{cancelled}");
            assert!(
                job.steps.is_empty(),
                "a job ran after its planner was cancelled"
            );
        }
        assert_eq!(stored(&passes).unwrap_or_default(), Vec::<String>::new());

        let again = sim.rerun_all(&cancelled).unwrap();
        green(&again);
        assert_eq!(ran(&again), PLANNED, "{again}");
    }
}

#[test]
fn a_cancelled_job_leaves_no_pass_and_its_dependent_doesnt_skip() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (repo, mut sim, passes) in both() {
        let sha = repo.commit("initial");
        // `test` needs `build`: cancelled while building, both end cancelled (`test` with no
        // runner, never skipped); a job that hadn't started ends cancelled too, as on GitHub.
        let cancelled = cancelled_run(&mut sim, &sha, "build", "Build");
        assert_eq!(
            cancelled.job("build").result,
            Outcome::Cancelled,
            "{cancelled}"
        );
        assert_eq!(
            cancelled.job("test").result,
            Outcome::Cancelled,
            "{cancelled}"
        );
        assert!(cancelled.job("test").steps.is_empty(), "{cancelled}");
        let check = &cancelled
            .job("cigen_gate")
            .step("Check the jobs' results")
            .log;
        assert!(check.contains("`build` was cancelled"), "{cancelled}");
        let (done, unfinished) = finished(&cancelled);
        if let Some(jobs) = stored(&passes) {
            assert_eq!(jobs, done, "only a job that finished has a pass");
        }

        // "Re-run all jobs" runs what didn't pass and skips what did.
        let rerun = sim.rerun_all(&cancelled).unwrap();
        green(&rerun);
        assert_eq!(ran(&rerun), unfinished, "{rerun}");
        assert!(ran(&run(&mut sim, &push(&sha))).is_empty());
    }
}

#[test]
fn a_job_cancelled_after_its_work_still_has_no_pass() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for (repo, mut sim, passes) in both() {
        let sha = repo.commit("initial");
        // Cancelled at the very step that marks the job passed: its tests ran, but it didn't
        // finish, so nothing may skip it.
        let cancelled = cancelled_run(&mut sim, &sha, "test", "Mark the job passed");
        assert_eq!(
            cancelled.job("test").result,
            Outcome::Cancelled,
            "{cancelled}"
        );
        let (done, unfinished) = finished(&cancelled);
        if let Some(jobs) = stored(&passes) {
            assert_eq!(jobs, done);
        }
        // `test` runs again, with `build` (a running job gets every job it needs).
        let expected: Vec<&str> = PLANNED
            .into_iter()
            .filter(|job| *job == "build" || unfinished.contains(job))
            .collect();
        let next = run(&mut sim, &push(&sha));
        green(&next);
        assert_eq!(ran(&next), expected, "{next}");
    }
}
