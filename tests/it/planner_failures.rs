//! The GitHub planner when things go wrong: a crashed planner with jobs after the planned ones,
//! a failure hidden by `continue-on-error`, cancelled runs, jobs with their own status
//! functions, and several planned workflows.

use crate::support;

use cigen_mockci::{Check, Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::planner::{
    PLANNED, break_planner, fixture, fixture_with, fixture_with_jobs, green, ran, run,
};
use support::skip::{WORKFLOW, push, simulator};

/// `report` has no inputs, so the planner doesn't plan it, and it needs `test`; `publish` needs
/// only `report`, so it follows a planned job through an unplanned one.
const AFTER_TEST: &str = "      report:\n        image: rust:latest\n        needs: [test]\n        \
     steps:\n          - run: { name: Report, command: echo report }\n      \
     publish:\n        image: rust:latest\n        needs: [report]\n        \
     steps:\n          - run: { name: Publish, command: echo publish }\n";

/// GitHub's implicit `success()` covers every job a job depends on, directly or not, so a failed
/// `cigen_plan` would skip `report` and `publish` without the condition cigen gives them.
#[test]
fn jobs_after_planned_ones_run_when_the_planner_crashes() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with_jobs("", "", AFTER_TEST);
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    let broken = run(&mut sim, &push(&sha));
    assert_eq!(
        broken.job("cigen_plan").result,
        Outcome::Failure,
        "{broken}"
    );
    green(&broken);
    assert_eq!(ran(&broken), PLANNED, "{broken}");
    for job in ["report", "publish"] {
        assert_eq!(broken.job(job).result, Outcome::Success, "{job}\n{broken}");
    }

    // And when `test` fails, `report` and `publish` don't run, as GitHub's rule would have it.
    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let failing = run(&mut sim, &push(&repo.commit("fail the tests")));
    for job in ["report", "publish"] {
        assert_eq!(
            failing.job(job).result,
            Outcome::Skipped,
            "{job}\n{failing}"
        );
    }
    assert_eq!(
        failing.job("cigen_gate").result,
        Outcome::Failure,
        "{failing}"
    );
}

/// A job with job-level `continue-on-error` that fails reports `success` to the gate (as GitHub
/// does: MOCK_CI.md cites the run), so the gate checks the job's own `cigen_passed` output.
#[test]
fn a_failure_hidden_by_continue_on_error_is_never_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with("        github:\n          continue-on-error: true\n", "");
    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");

    let first = run(&mut sim, &push(&sha));
    assert_eq!(
        first.job("test").check_conclusion(),
        Outcome::Failure,
        "{first}"
    );
    // The job asked for its failure not to fail the workflow, so the gate passes...
    green(&first);
    // ...but records no pass for it, and the same commit runs it again.
    assert!(!first.job("cigen_gate").ran("Record test"), "{first}");
    assert!(first.job("cigen_gate").ran("Record build"), "{first}");
    let again = run(&mut sim, &push(&sha));
    assert_eq!(ran(&again), ["build", "test"], "{again}");
    assert_eq!(
        again.job("test").check_conclusion(),
        Outcome::Failure,
        "{again}"
    );
}

/// A job whose `if` uses a status function decides for itself what its needs' results mean:
/// the planner leaves its `if` alone, and doesn't run the jobs it needs for it.
#[test]
fn a_job_with_its_own_status_function_keeps_it() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let notify = "      notify:\n        image: rust:latest\n        needs: [test]\n        \
                  inputs: ['src/**']\n        github:\n          if: failure()\n        \
                  steps:\n          - run: { name: Notify, command: echo notify }\n";
    let repo = fixture_with_jobs("", "", notify);
    let workflow = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let generated: serde_yaml::Value = serde_yaml::from_str(&workflow).unwrap();
    assert_eq!(
        generated["jobs"]["notify"]["if"].as_str(),
        Some("failure()")
    );

    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let mut sim = simulator(&repo);
    let failing = run(&mut sim, &push(&repo.commit("initial")));
    assert_eq!(failing.job("notify").result, Outcome::Success, "{failing}");

    repo.write("tests/test.sh", "echo testing\n");
    let sha = repo.commit("fix the tests");
    let fixed = run(&mut sim, &push(&sha));
    green(&fixed);
    assert_eq!(fixed.job("notify").result, Outcome::Skipped, "{fixed}");

    // `notify` doesn't make `test` run: everything passed, so nothing runs.
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(ran(&again).is_empty(), "{again}");
    assert_eq!(again.job("notify").result, Outcome::Skipped, "{again}");
}

fn gate_failed(run: &RunReport) {
    assert_eq!(run.conclusion, Outcome::Cancelled, "{run}");
    assert_eq!(run.job("cigen_gate").result, Outcome::Failure, "{run}");
    assert_eq!(run.checks().get("cigen_gate"), Check::Failure);
}

#[test]
fn a_cancelled_job_fails_the_gate_and_runs_again() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    sim.cancel_during("test", "Run tests");
    let cancelled = run(&mut sim, &push(&sha));
    gate_failed(&cancelled);
    assert_eq!(
        cancelled.job("test").result,
        Outcome::Cancelled,
        "{cancelled}"
    );
    assert!(
        !cancelled.job("cigen_gate").ran("Record test"),
        "{cancelled}"
    );

    // The cancel was for that run only. `docs` passed before the cancel and skips now.
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "test"], "{again}");
}

/// A cancel while `cigen_plan` runs: GitHub cancels every planned job that hadn't started (their
/// `!cancelled()` is false), so the gate sees `cancelled`, and nothing is recorded.
#[test]
fn a_cancel_during_the_planner_fails_the_gate_and_runs_everything_next_time() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    sim.cancel_during("cigen_plan", "Plan the jobs");
    let cancelled = run(&mut sim, &push(&sha));
    gate_failed(&cancelled);
    for job in PLANNED {
        let job = cancelled.job(job);
        assert_eq!(job.result, Outcome::Cancelled, "{cancelled}");
        assert!(job.steps.is_empty(), "{cancelled}");
    }

    let next = run(&mut sim, &push(&sha));
    green(&next);
    assert_eq!(ran(&next), PLANNED, "{next}");
}

/// Each planned workflow gets its own required check, so one workflow's gate never stands in
/// for another's.
#[test]
fn several_planned_workflows_each_name_their_gate() {
    let repo = FixtureRepo::new();
    let workflow = |name: &str| {
        format!(
            "  {name}:\n    skip: planner\n    jobs:\n      {name}_build:\n        \
             image: rust:latest\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Build, command: echo build }}\n"
        )
    };
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n{}{}",
            workflow("ci"),
            workflow("nightly")
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    for name in ["ci", "nightly"] {
        let path = repo.path().join(format!(".github/workflows/{name}.yml"));
        let generated: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
        let jobs = generated["jobs"].as_mapping().unwrap();
        assert!(jobs.contains_key(format!("cigen_gate_{name}")), "{jobs:?}");
        assert!(!jobs.contains_key("cigen_gate"), "{jobs:?}");
    }

    let mut sim = simulator(&repo);
    let ci = run(&mut sim, &push(&repo.commit("initial")));
    assert_eq!(ci.job("cigen_gate_ci").result, Outcome::Success, "{ci}");
}

/// `success()` in a job's own `if` only repeats GitHub's implicit check, which a need the plan
/// skipped would fail: cigen turns it into the planner's need clauses, so the job is planned like
/// any other and runs when its inputs change.
#[test]
fn a_job_whose_if_uses_success_runs_when_its_inputs_change() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let integ = "      integ:\n        image: rust:latest\n        needs: [build]\n        \
                 inputs: ['integ/**']\n        github:\n          \
                 if: ${{ success() && github.event_name == 'push' }}\n        \
                 steps:\n          - run: { name: Integrate, command: sh integ/run.sh }\n";
    let repo = fixture_with_jobs("", "", integ);
    repo.write("integ/run.sh", "echo integrating\n");
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&repo.commit("initial")));
    green(&first);
    assert_eq!(first.job("integ").result, Outcome::Success, "{first}");

    // Only `integ`'s input changed: it runs (and so does `build`, which it needs), fails, and
    // fails the gate. Left to GitHub's `success()`, it was skipped and the gate stayed green.
    repo.write("integ/run.sh", "echo broken; exit 1\n");
    let broken = run(&mut sim, &push(&repo.commit("break integ")));
    assert_eq!(ran(&broken), ["build"], "{broken}");
    assert_eq!(broken.job("integ").result, Outcome::Failure, "{broken}");
    assert_eq!(
        broken.job("cigen_gate").result,
        Outcome::Failure,
        "{broken}"
    );
}

/// A planned job that times out ends `cancelled` without cancelling the run (as on GitHub; see
/// MOCK_CI.md): the gate fails on it, nothing records it, and it runs again.
#[test]
fn a_planned_job_that_times_out_fails_the_gate_and_runs_again() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with("        github:\n          timeout-minutes: 10\n", "");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    sim.time_out_during("test", "Run tests");
    let timed_out = run(&mut sim, &push(&sha));
    assert_eq!(timed_out.conclusion, Outcome::Failure, "{timed_out}");
    assert_eq!(
        timed_out.job("test").result,
        Outcome::Cancelled,
        "{timed_out}"
    );
    assert_eq!(
        timed_out.job("cigen_gate").result,
        Outcome::Failure,
        "{timed_out}"
    );
    assert!(
        !timed_out.job("cigen_gate").ran("Record test"),
        "{timed_out}"
    );

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "test"], "{again}");
}

/// A job others need that times out: they're skipped (their implicit `success()` is false and
/// the run isn't cancelled), the gate fails, and only the job that passed is recorded.
#[test]
fn a_needed_job_that_times_out_skips_its_dependents() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let sha = break_planner(&repo, "  build:\n", "  build:\n    timeout-minutes: 10\n");
    let mut sim = simulator(&repo);
    sim.time_out_during("build", "Build");
    let timed_out = run(&mut sim, &push(&sha));
    assert_eq!(timed_out.conclusion, Outcome::Failure, "{timed_out}");
    assert_eq!(
        timed_out.job("build").result,
        Outcome::Cancelled,
        "{timed_out}"
    );
    assert_eq!(
        timed_out.job("test").result,
        Outcome::Skipped,
        "{timed_out}"
    );
    let gate = timed_out.job("cigen_gate");
    assert_eq!(gate.result, Outcome::Failure, "{timed_out}");
    assert!(!gate.ran("Record build"), "{timed_out}");
    assert!(!gate.ran("Record test"), "{timed_out}");
    assert!(gate.ran("Record docs"), "{timed_out}");

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "test"], "{again}");
}

/// A job with job-level `continue-on-error` that times out reports `success` to the gate (as
/// on GitHub), so the gate passes, but the job never marked itself passed: no pass is recorded,
/// and it runs again.
#[test]
fn a_timeout_hidden_by_continue_on_error_is_never_recorded() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture_with(
        "        github:\n          continue-on-error: true\n          timeout-minutes: 10\n",
        "",
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    sim.time_out_during("test", "Run tests");
    let timed_out = run(&mut sim, &push(&sha));
    assert_eq!(
        timed_out.job("test").result,
        Outcome::Success,
        "{timed_out}"
    );
    green(&timed_out);
    assert!(
        !timed_out.job("cigen_gate").ran("Record test"),
        "{timed_out}"
    );
    assert!(
        timed_out.job("cigen_gate").ran("Record build"),
        "{timed_out}"
    );

    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "test"], "{again}");
}

/// A planner that times out leaves its plan empty, and the run isn't cancelled, so every job
/// runs (`!cancelled()` holds) and the gate, which doesn't need `cigen_plan`, judges them.
#[test]
fn a_planner_that_times_out_runs_everything() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));

    let sha = break_planner(
        &repo,
        "  cigen_plan:\n",
        "  cigen_plan:\n    timeout-minutes: 5\n",
    );
    sim.time_out_during("cigen_plan", "Plan the jobs");
    let timed_out = run(&mut sim, &push(&sha));
    assert_eq!(
        timed_out.job("cigen_plan").result,
        Outcome::Cancelled,
        "{timed_out}"
    );
    // The run fails on the planner's `cancelled`, but the required check passes: every job ran.
    assert_eq!(timed_out.conclusion, Outcome::Failure, "{timed_out}");
    green(&timed_out);
    assert_eq!(ran(&timed_out), PLANNED, "{timed_out}");
}

/// A workflow's `defaults.run.shell` would apply to the planner's and the gate's steps too, so
/// they say `shell: bash`, which their scripts are written for.
#[test]
fn the_planner_and_gate_keep_bash_under_a_default_shell() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture();
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(
        ".cigen/config.yml",
        &format!("github:\n  defaults:\n    run:\n      shell: sh\n{config}"),
    )
    .generate();
    let workflow: serde_yaml::Value =
        serde_yaml::from_str(&std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap())
            .unwrap();
    assert_eq!(
        workflow["defaults"]["run"]["shell"].as_str(),
        Some("sh"),
        "{workflow:?}"
    );
    for job in ["cigen_plan", "cigen_gate"] {
        for step in workflow["jobs"][job]["steps"].as_sequence().unwrap() {
            if step.get("run").is_some() {
                assert_eq!(step["shell"].as_str(), Some("bash"), "{job}: {step:?}");
            }
        }
    }
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(ran(&again).is_empty(), "{again}");
}

const WARN: &str = "Warn if the planner made no plan";
const WARNING: &str = "::warning title=Skipping was off::cigen_plan made no plan for this run";

/// The gate passes on the jobs' own results when the planner fails, but says skipping was off,
/// with an annotation, so a broken planner doesn't go unnoticed. A planner that works, whether
/// its plan runs jobs or skips them all, gets no warning.
#[test]
fn the_gate_warns_when_the_planner_made_no_plan() {
    let breakages = [
        (
            "        cigen plan --github-hashes",
            "        exit 3\n        cigen plan --github-hashes",
        ),
        (
            "        cigen plan --github-decide",
            "        exit 3\n        cigen plan --github-decide",
        ),
        ("  cigen_plan:\n", "  cigen_plan:\n    if: ${{ false }}\n"),
    ];
    for (from, to) in breakages {
        let repo = fixture();
        let mut sim = simulator(&repo);
        let first = run(&mut sim, &push(&repo.commit("initial")));
        green(&first);
        assert!(!first.job("cigen_gate").ran(WARN), "{first}");
        let skipped = run(&mut sim, &push(&repo.commit("again")));
        green(&skipped);
        assert!(ran(&skipped).is_empty(), "{skipped}");
        assert!(!skipped.job("cigen_gate").ran(WARN), "{skipped}");

        let sha = break_planner(&repo, from, to);
        let broken = run(&mut sim, &push(&sha));
        green(&broken);
        assert_eq!(ran(&broken), PLANNED, "{to}\n{broken}");
        let gate = broken.job("cigen_gate");
        assert!(gate.ran(WARN), "{to}\n{broken}");
        assert!(gate.step(WARN).log.contains(WARNING), "{to}\n{broken}");
    }
}

/// A planner that times out made no plan either.
#[test]
fn the_gate_warns_when_the_planner_times_out() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    let sha = break_planner(
        &repo,
        "  cigen_plan:\n",
        "  cigen_plan:\n    timeout-minutes: 5\n",
    );
    sim.time_out_during("cigen_plan", "Plan the jobs");
    let timed_out = run(&mut sim, &push(&sha));
    green(&timed_out);
    let gate = timed_out.job("cigen_gate");
    assert!(gate.step(WARN).log.contains(WARNING), "{timed_out}");
}

/// A job that fails while the planner is broken still fails the gate: the warning never
/// replaces the check.
#[test]
fn a_failing_job_still_fails_the_gate_when_the_planner_made_no_plan() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    let broken = run(&mut sim, &push(&sha));
    let gate = broken.job("cigen_gate");
    assert!(gate.ran(WARN), "{broken}");
    assert_eq!(gate.result, Outcome::Failure, "{broken}");
}
