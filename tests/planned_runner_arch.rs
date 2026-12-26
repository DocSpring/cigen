//! STATUS known problem 49: a planned job's pass key names no architecture, since the plan looks
//! the pass up before a runner picks the job up. A label set that machines of both
//! architectures serve (a self-hosted pool) must not reuse an x64 run's pass on an Arm machine.
//! The planner leaves such a job out, and the job checks its own pass under a key that names
//! `runner.arch`.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, WORKFLOW, push, simulator};

/// One job, `build`, under the planner, with `extra` added to it (its runner).
fn repo(extra: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        image: ubuntu-latest\n        inputs: ['src/**']\n{extra}        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n"
        ),
    )
    .write("src/build.sh", "echo \"building on $RUNNER_ARCH\"\n")
    .generate();
    repo
}

/// Whether `build` did its work in `run`: neither the plan nor its own skip step skipped it.
fn built(run: &RunReport) -> bool {
    let build = run.job("build");
    if build.result == Outcome::Skipped {
        return false;
    }
    assert_eq!(build.result, Outcome::Success, "{run}");
    let skipped_in_job = build
        .steps
        .iter()
        .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success);
    build.ran("Build") && !skipped_in_job
}

/// Runs on an x64 machine of the pool twice (the second skips), then on an Arm one at the same
/// commit, which must run.
fn moves_to_arm64(repo: &FixtureRepo, sim: &mut Simulator) {
    sim.pool_arch("X64");
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(!built(&again), "{again}");

    sim.pool_arch("ARM64");
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(
        built(&moved),
        "the job skipped on an Arm machine with the x64 run's pass: {moved}"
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

/// A self-hosted pool's labels name no architecture.
#[test]
fn a_self_hosted_pool_without_an_architecture_label_runs_on_the_other_architecture() {
    let repo = repo("        github:\n          runs-on: [self-hosted, linux]\n");
    let mut sim = simulator(&repo);
    moves_to_arm64(&repo, &mut sim);
}

/// An expression runner with `runner_platform: linux`: the planner hashes the labels it resolves
/// to, but these name no architecture either.
#[test]
fn a_stated_platform_without_an_architecture_runs_on_the_other_architecture() {
    let repo = repo(
        "        runner_platform: linux\n        github:\n          \
         runs-on: '${{ fromJSON(vars.RUNNER) }}'\n",
    );
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "[\"self-hosted\", \"linux\"]");
    moves_to_arm64(&repo, &mut sim);
}

/// With an architecture label the planner plans the job, and its pass skips it on the same pool.
#[test]
fn an_architecture_label_plans_the_job() {
    let repo = repo("        github:\n          runs-on: [self-hosted, linux, X64]\n");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(again.job("build").result, Outcome::Skipped, "{again}");
}

/// A larger runner's own label (`ubuntu-24.04-arm-8core`) is a name its owner chose, so it names
/// no architecture, however it reads. The planner leaves the job out, and an x64 run's pass
/// doesn't skip it on an Arm machine.
#[test]
fn a_larger_runners_own_label_runs_on_the_other_architecture() {
    for label in ["ubuntu-24.04-8core", "ubuntu-24.04-arm-8core"] {
        let repo = repo(&format!("        github:\n          runs-on: {label}\n"));
        let mut sim = simulator(&repo);
        moves_to_arm64(&repo, &mut sim);
    }
}

/// With `runner_platform: linux-x64`, a larger runner's job is planned, and its pass skips it on
/// the same runners. The planner trusts the stated platform, as for any job that states one, so
/// when an Arm machine picks the job up to run it, the job fails its platform check: it never
/// records an Arm run's pass as an x64 one.
#[test]
fn a_larger_runner_with_a_stated_architecture_is_planned_and_checked() {
    let repo = repo(
        "        runner_platform: linux-x64\n        github:\n          runs-on: ubuntu-24.04-8core\n",
    );
    let mut sim = simulator(&repo);
    sim.pool_arch("X64");
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert!(built(&first), "{first}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(again.job("build").result, Outcome::Skipped, "{again}");

    sim.pool_arch("ARM64");
    repo.write("src/build.sh", "echo \"building again on $RUNNER_ARCH\"\n");
    let sha = repo.commit("arm");
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    let build = moved.job("build");
    assert_eq!(build.result, Outcome::Failure, "{moved}");
    assert!(!build.ran("Build"), "{moved}");
}
