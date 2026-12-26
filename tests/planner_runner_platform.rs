//! A job whose `runs-on` is an expression cigen can't resolve, under the GitHub planner
//! (`skip: planner`). The planner leaves it out, since it might run on Windows, unless the job
//! states its platform with `runner_platform`; then it's planned like a job on a label naming
//! that platform: it skips when its inputs are unchanged, and runs when one changes, or when
//! the expression resolves to another runner. A job that lands on another platform fails its
//! first step, so it never passes there.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::plan_reasons::{reason_of, reasons};
use support::planner::{PLANNED, change, fixture_with, fixture_with_jobs, green, ran, run};
use support::skip::{push, simulator};

/// A `runs-on` that a repository variable may set, falling back to a literal label.
const EXPRESSION_RUNNER: &str =
    "        github:\n          runs-on: ${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}\n";

#[test]
fn a_stated_platform_plans_a_job_on_an_expression_runner() {
    let repo = fixture_with(
        &format!("{EXPRESSION_RUNNER}        runner_platform: linux-x64\n"),
        "",
    );
    assert_eq!(
        reason_of(&repo, "test").0,
        "looks_up",
        "{:?}",
        reasons(&repo)
    );

    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = run(&mut sim, &push(&sha));
    green(&first);
    assert_eq!(ran(&first), PLANNED, "{first}");
    let second = run(&mut sim, &push(&sha));
    green(&second);
    assert!(ran(&second).is_empty(), "{second}");

    // Planned, it still runs when one of its inputs changes.
    let sha = change(&repo, "tests/test.sh", "echo testing again\n");
    let changed = run(&mut sim, &push(&sha));
    green(&changed);
    assert_eq!(ran(&changed), ["build", "test"], "{changed}");

    // The stated platform is part of the job's definition, so changing it reruns the job (and
    // `build`, which it needs), while `docs` still skips.
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    repo.write(
        ".cigen/config.yml",
        &config.replace("runner_platform: linux-x64", "runner_platform: linux"),
    )
    .generate();
    let sha = repo.commit("state the platform without its architecture");
    let restated = run(&mut sim, &push(&sha));
    green(&restated);
    assert_eq!(ran(&restated), ["build", "test"], "{restated}");
}

#[test]
fn without_a_stated_platform_the_job_is_left_out() {
    let repo = fixture_with(EXPRESSION_RUNNER, "");
    let (verdict, reason) = reason_of(&repo, "test");
    assert_eq!(verdict, "runs");
    assert!(reason.contains("runner_platform"), "{reason}");

    // Left out, it runs on every push, and so does `build`, which it needs.
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    green(&run(&mut sim, &push(&sha)));
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(ran(&again), ["build", "test"], "{again}");
}

/// `e2e`, a job on the runner itself (no container) whose runner is the expression and which
/// states Linux.
const E2E: &str = "      e2e:\n        image: ubuntu-latest\n        inputs: ['tests/**']\n\
                   \x20       runner_platform: linux-x64\n\
                   \x20       github:\n          runs-on: ${{ fromJSON(vars.RUNNER || '\"ubuntu-latest\"') }}\n\
                   \x20       steps:\n          - run: { name: End to end, command: sh tests/test.sh }\n";

/// The runner's variable changes, and no file does: the job's hash covers what its `runs-on`
/// resolved to, so it runs again, and on another platform than the one it states its first step
/// fails it, so it records no pass. On the stated platform again it passes and skips after.
#[test]
fn a_runner_that_resolves_elsewhere_reruns_the_job() {
    let repo = fixture_with_jobs("", "", E2E);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let did_work = |run: &RunReport| run.job("e2e").result != Outcome::Skipped;
    green(&run(&mut sim, &push(&sha)));
    let same = run(&mut sim, &push(&sha));
    green(&same);
    assert!(!did_work(&same), "{same}");

    // Another Linux runner: the job reruns, and passes, and the others still skip.
    sim.var("RUNNER", "\"ubuntu-24.04\"");
    let other_linux = run(&mut sim, &push(&sha));
    green(&other_linux);
    assert!(did_work(&other_linux), "{other_linux}");
    assert!(ran(&other_linux).is_empty(), "{other_linux}");
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert!(!did_work(&again), "{again}");

    // Windows or macOS: the job runs, and its platform check fails it.
    for runner in ["\"windows-latest\"", "\"macos-latest\""] {
        sim.var("RUNNER", runner);
        let elsewhere = run(&mut sim, &push(&sha));
        let e2e = elsewhere.job("e2e");
        assert_eq!(e2e.result, Outcome::Failure, "{runner}\n{elsewhere}");
        assert_eq!(
            e2e.step("Check the runner's platform").outcome,
            Outcome::Failure,
            "{elsewhere}"
        );
        // It still fails on the next push: nothing recorded a pass.
        let next = run(&mut sim, &push(&sha));
        assert_eq!(next.job("e2e").result, Outcome::Failure, "{runner}\n{next}");
    }

    // Back on Linux it passes, and then skips.
    sim.var("RUNNER", "\"ubuntu-24.04\"");
    green(&run(&mut sim, &push(&sha)));
    assert!(!did_work(&run(&mut sim, &push(&sha))));
}

/// A cigen `matrix:` job whose runner reads the matrix inside the expression: each instance's
/// `runs-on` has its own entry filled in, so each hashes its own runner. Moving instance `b`'s
/// runner reruns `b` (whose platform check then fails it) and leaves `a` skipping.
#[test]
fn each_matrix_instance_hashes_its_own_runner() {
    let repo = support::fixture_repo::FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
         matrix:\n          lane: [a, b]\n        inputs: ['src/**']\n        runner_platform: linux-x64\n        \
         github:\n          runs-on: \"${{ matrix.lane == 'a' && vars.RUNNER_A || vars.RUNNER_B }}\"\n        \
         steps:\n          - run: { name: Run tests, command: sh src/t.sh }\n",
    )
    .write("src/t.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    sim.var("RUNNER_A", "ubuntu-latest")
        .var("RUNNER_B", "ubuntu-latest");
    let sha = repo.commit("initial");
    let result = |run: &RunReport, job: &str| run.job(job).result;
    green(&run(&mut sim, &push(&sha)));
    let same = run(&mut sim, &push(&sha));
    green(&same);
    assert_eq!(result(&same, "test-a"), Outcome::Skipped, "{same}");
    assert_eq!(result(&same, "test-b"), Outcome::Skipped, "{same}");

    // Another Linux runner for `b` alone: `b` reruns and passes, `a` still skips.
    sim.var("RUNNER_B", "ubuntu-24.04");
    let moved = run(&mut sim, &push(&sha));
    green(&moved);
    assert_eq!(result(&moved, "test-a"), Outcome::Skipped, "{moved}");
    assert_eq!(result(&moved, "test-b"), Outcome::Success, "{moved}");

    // macOS for `b`: it runs, and its platform check fails it.
    sim.var("RUNNER_B", "macos-latest");
    let elsewhere = run(&mut sim, &push(&sha));
    assert_eq!(
        result(&elsewhere, "test-a"),
        Outcome::Skipped,
        "{elsewhere}"
    );
    let b = elsewhere.job("test-b");
    assert_eq!(b.result, Outcome::Failure, "{elsewhere}");
    assert_eq!(
        b.step("Check the runner's platform").outcome,
        Outcome::Failure,
        "{elsewhere}"
    );
}
