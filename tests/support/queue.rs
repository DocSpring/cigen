//! Helpers for "main after the queue": a planner fixture whose pull request changed `build`
//! and `test`, a merge group that tested it, and the push of that commit to `main`.

use super::fixture_repo::FixtureRepo;
use super::planner::{change, green, ran, run};
use super::skip::{push, simulator};
use cigen_mockci::{Event, RunReport, Simulator};

/// The plan's reason for a job skipped on the merge group's pass.
pub fn queue_reason(group: &RunReport) -> String {
    format!(
        "passed with this hash in the merge group that tested this commit (run {})",
        group.run_id
    )
}

pub fn merge_group(number: u64, sha: &str) -> Event {
    Event::MergeGroup {
        number,
        base: "main".into(),
        sha: sha.into(),
    }
}

/// The plan job's log: its lookups, the queue's steps and the plan.
pub fn plan_log(run: &RunReport) -> String {
    run.job("cigen_plan")
        .steps
        .iter()
        .map(|step| format!("[{}]\n{}\n", step.name, step.log))
        .collect()
}

/// `main` passed every job at the first commit; then a pull request changes `src/`, so `build`
/// and `test` run, and `docs` keeps main's pass. Returns the simulator and the changed commit,
/// ready for its merge group. `before_commit` may change the repository first (it's committed
/// with the change).
pub fn changed(
    repo: &FixtureRepo,
    before_commit: impl FnOnce(&FixtureRepo),
) -> (Simulator, String) {
    let mut sim = simulator(repo);
    let base = repo.commit("initial");
    green(&run(&mut sim, &push(&base)));
    repo.switch("feature", true);
    before_commit(repo);
    let sha = change(repo, "src/build.sh", "echo building, changed\n");
    (sim, sha)
}

/// The merge group of `sha`, which must pass and run `build` and `test`.
pub fn group(sim: &mut Simulator, number: u64, sha: &str) -> RunReport {
    let group = run(sim, &merge_group(number, sha));
    green(&group);
    assert_eq!(ran(&group), ["build", "test"], "{group}");
    assert!(
        group
            .job("cigen_gate")
            .ran("Hand the passes to the default branch"),
        "{group}"
    );
    group
}

/// The push of `sha` to `main`, which must pass.
pub fn main_push(sim: &mut Simulator, sha: &str) -> RunReport {
    let main = run(sim, &push(sha));
    green(&main);
    main
}
