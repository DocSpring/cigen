//! A job whose `runs-on` is an expression cigen can't resolve, under the GitHub planner
//! (`skip: planner`). The planner leaves it out, since it might run on Windows, unless the job
//! states its platform with `runner_platform`; then it's planned like a job on a label naming
//! that platform: it skips when its inputs are unchanged, and runs when one changes.

mod support;

use support::plan_reasons::{reason_of, reasons};
use support::planner::{PLANNED, change, fixture_with, green, ran, run};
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

#[test]
fn a_stated_windows_platform_still_leaves_the_job_out() {
    let repo = fixture_with(
        &format!("{EXPRESSION_RUNNER}        runner_platform: windows-x64\n"),
        "",
    );
    let (verdict, reason) = reason_of(&repo, "test");
    assert_eq!(verdict, "runs");
    assert!(reason.contains("Windows"), "{reason}");
}
