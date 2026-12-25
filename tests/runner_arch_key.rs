//! Issue #258: a job whose runner is an expression moves from an x64 runner to an arm64 one on
//! the same OS, at the same commit. It must run there rather than skip on the x64 run's pass.
//! The in-job skip key names the runner's architecture (`runner.arch`) as well as its OS. Under
//! the planner, a job that states `runner_platform` without an architecture is left out (STATUS
//! known problem 49), so it checks its own pass under that key, with a pass store too.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use cigen_passstore::PassStore;
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;
use support::skip::{SKIP_STEP, WORKFLOW, push, simulator};

/// `runs-on` from the `RUNNER` repository variable.
const RUNS_ON: &str = "${{ vars.RUNNER }}";
const X64: &str = "ubuntu-24.04";
const ARM64: &str = "ubuntu-24.04-arm";

/// One job, `build`, on the variable's runner, with `top` and `extra` added to the config.
fn repo(top: &str, skip: &str, extra: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{top}workflows:\n  ci:\n{skip}    jobs:\n      \
             build:\n        image: ubuntu-latest\n        inputs: ['src/**']\n{extra}        \
             github:\n          runs-on: '{RUNS_ON}'\n        steps:\n          \
             - run: {{ name: Build, command: sh src/build.sh }}\n"
        ),
    )
    .write("src/build.sh", "echo \"building on $RUNNER_ARCH\"\n")
    .generate();
    repo
}

/// Whether `build` did its work in `run`.
fn built(run: &RunReport) -> bool {
    let build = run.job("build");
    assert_eq!(build.result, Outcome::Success, "{run}");
    let skipped_in_job = build
        .steps
        .iter()
        .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success);
    build.ran("Build") && !skipped_in_job
}

/// Runs on x64 twice (the second skips), then on arm64 at the same commit, which must run.
fn moves_to_arm64(repo: &FixtureRepo, sim: &mut Simulator, skipped: impl Fn(&RunReport) -> bool) {
    sim.var("RUNNER", X64);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(skipped(&again), "{again}");

    sim.var("RUNNER", ARM64);
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(
        built(&moved),
        "the job skipped on arm64 with the x64 pass: {moved}"
    );
    assert!(
        moved
            .job("build")
            .steps
            .iter()
            .any(|step| step.log.contains("building on ARM64")),
        "{moved}"
    );
}

/// In the job: the runner can't be resolved when cigen generates, so the hash covers its text,
/// and the skip key tells the runs apart.
#[test]
fn an_unresolved_runner_moving_to_arm64_runs_in_the_job() {
    let repo = repo("", "", "");
    let mut sim = simulator(&repo);
    moves_to_arm64(&repo, &mut sim, |run| !built(run));
}

/// Under the planner, with the Actions cache: the job states only its OS, so the planner leaves
/// it out and it skips in the job.
#[test]
fn a_planned_runner_moving_to_arm64_runs_with_the_actions_cache() {
    let repo = repo(
        "",
        "    skip: planner\n",
        "        runner_platform: linux\n",
    );
    let mut sim = simulator(&repo);
    moves_to_arm64(&repo, &mut sim, |run| !built(run));
}

/// Under the planner, with a pass store: left out the same way.
#[test]
fn a_planned_runner_moving_to_arm64_runs_with_a_pass_store() {
    let store = PassStore::start().expect("start the pass store");
    store.set_default_branch(42, "main");
    let top = format!("pass_store:\n  url: {}\n", store.url());
    let repo = repo(
        &top,
        "    skip: planner\n",
        "        runner_platform: linux\n",
    );
    let mut sim = simulator(&repo);
    sim.repository_ids(42, 7);
    sim.oidc_provider(store.oidc());
    moves_to_arm64(&repo, &mut sim, |run| !built(run));
}

/// `runner_platform: linux` names no architecture, so the planner leaves the job out (STATUS
/// known problem 49) and `cigen plan` says why; `linux-x64` plans it.
#[test]
fn a_stated_platform_without_an_architecture_is_left_out_of_the_plan() {
    let stated = repo(
        "",
        "    skip: planner\n",
        "        runner_platform: linux\n",
    );
    let (verdict, reason) = reason_of(&stated, "build");
    assert_eq!(verdict, "runs", "{reason}");
    assert!(reason.contains("doesn't fix an architecture"), "{reason}");

    let pinned = repo(
        "",
        "    skip: planner\n",
        "        runner_platform: linux-x64\n",
    );
    let (verdict, reason) = reason_of(&pinned, "build");
    assert!(!reason.contains("architecture"), "{verdict}: {reason}");
}
