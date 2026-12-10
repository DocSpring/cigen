//! Command inputs (#242) under the planner (`skip: planner`), end to end in mockci: the plan runs
//! each command once and hands each job what it printed (`command_outputs_<job>`), and the job
//! hashes that and gives it to its steps, even when its own run of the command would print
//! something else. A new output in the plan reruns the job; the same output skips it.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{push, simulator};

/// A planned test job whose command input reads `$VALUE_FILE`, which the job's own `env:` points
/// at `job_value` while the plan reads the simulator's. Its step writes `TOOL_VERSION` to
/// `seen`.
fn project(job_value: &std::path::Path, seen: &std::path::Path) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            r#"provider: github
workflows:
  ci:
    skip: planner
    jobs:
      test:
        image: ubuntu-latest
        env:
          VALUE_FILE: {job_value}
        inputs:
          - src/**
          - command: cat "$VALUE_FILE"
            name: TOOL_VERSION
        steps:
          - run:
              name: Run tests
              command: printf '%s' "${{TOOL_VERSION-unset}}" > {seen}
"#,
            job_value = job_value.display(),
            seen = seen.display()
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

#[test]
fn the_job_hashes_and_uses_what_the_plan_ran() {
    let dir = seen_dir();
    let (plan_value, job_value, seen) = (
        dir.path().join("plan"),
        dir.path().join("job"),
        dir.path().join("seen"),
    );
    std::fs::write(&plan_value, "planned\n").unwrap();
    std::fs::write(&job_value, "the job's own run\n").unwrap();
    let repo = project(&job_value, &seen);
    let mut sim = simulator(&repo);
    sim.runner_env("VALUE_FILE", &plan_value.display().to_string());
    let sha = repo.commit("initial");
    let mut run = || support::planner::run(&mut sim, &push(&sha));

    let first = run();
    // No "differs from the plan": the job hashed the plan's output, not its own run's.
    support::planner::green(&first);
    assert!(first.job("test").ran("Run tests"), "{first}");
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "planned");

    let second = run();
    support::planner::green(&second);
    assert!(
        second.job("test").steps.is_empty(),
        "the plan's output passed: the plan skips the job\n{second}"
    );

    std::fs::write(&plan_value, "moved\n").unwrap();
    let third = run();
    support::planner::green(&third);
    assert!(
        third.job("test").ran("Run tests"),
        "the plan's output moved: the job must run\n{third}"
    );
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "moved");
}

/// A command that fails in the plan makes the job run, every time, with an empty variable, and
/// the job doesn't run the command again.
#[test]
fn a_command_that_fails_in_the_plan_runs_the_job_every_time() {
    let dir = seen_dir();
    let (job_value, seen) = (dir.path().join("job"), dir.path().join("seen"));
    std::fs::write(&job_value, "the job's own run\n").unwrap();
    let repo = project(&job_value, &seen);
    let mut sim = simulator(&repo);
    sim.runner_env(
        "VALUE_FILE",
        &dir.path().join("missing").display().to_string(),
    );
    let sha = repo.commit("initial");
    for attempt in 0..2 {
        let run = support::planner::run(&mut sim, &push(&sha));
        support::planner::green(&run);
        assert!(run.job("test").ran("Run tests"), "attempt {attempt}\n{run}");
        assert_eq!(
            std::fs::read_to_string(&seen).unwrap(),
            "",
            "attempt {attempt}"
        );
    }
}

/// Two jobs list the same command with different timeouts: the plan runs it once for each, so
/// the job whose timeout runs out runs every time, and the other skips once it has passed.
#[test]
fn each_timeout_is_its_own_run() {
    let repo = FixtureRepo::new();
    let job = |id: &str, timeout: u64| {
        format!(
            "      {id}:\n        image: ubuntu-latest\n        inputs:\n          - src/**\n          \
             - {{ command: 'sleep 2; echo done', timeout: {timeout} }}\n        steps:\n          \
             - run:\n              name: Run {id}\n              command: echo {id}\n"
        )
    };
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n{}{}",
            job("hasty", 1),
            job("patient", 5)
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = support::planner::run(&mut sim, &push(&sha));
    support::planner::green(&first);
    assert!(first.job("hasty").ran("Run hasty"), "{first}");
    assert!(first.job("patient").ran("Run patient"), "{first}");
    let second = support::planner::run(&mut sim, &push(&sha));
    support::planner::green(&second);
    assert!(
        second.job("hasty").ran("Run hasty"),
        "its command timed out: it runs every time\n{second}"
    );
    assert!(
        second.job("patient").steps.is_empty(),
        "its own run of the command passed: it skips\n{second}"
    );
}

/// A directory under `/tmp` for the files the job's step writes: cigen places a step's writes
/// to `/tmp`, while a path elsewhere outside the project would keep the job from skipping.
fn seen_dir() -> tempfile::TempDir {
    tempfile::Builder::new()
        .prefix("cigen-command-inputs-")
        .tempdir_in("/tmp")
        .unwrap()
}
