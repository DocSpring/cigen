//! cigen keeps its runner state out of the checkout (#318): pass markers under
//! `~/.cache/cigen/skip-cache/`, the file-hash cache and the cigen an install job built under
//! `$RUNNER_TEMP/cigen/`. A job that fails on any untracked or ignored file in the checkout
//! (`git status --porcelain --ignored`, as formatters and untracked-file checks see it) passes
//! with a skip flow, as it does without one, whether it hashes its inputs or not, in either
//! mode.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

/// A step command that fails when the checkout holds anything git doesn't track, ignored files
/// included, or any of the directories cigen once kept its state in. `prebuilt/` is the test's
/// own (the build job copies the test's cigen from there).
const CLEAN_CHECKOUT: &str = "test -z \"$(git status --porcelain --ignored -- . ':!prebuilt')\" \
     && test ! -e .cigen/cache && test ! -e .cigen/skip-cache && test ! -e .cigen/bin";

/// The `test` job: inputs `src/**` (unless `inputs` is empty), a test step, and a step that
/// fails on any untracked file.
fn test_job(inputs: &str) -> String {
    let inputs = if inputs.is_empty() {
        String::new()
    } else {
        format!("        inputs: [{inputs}]\n")
    };
    format!(
        "      test:\n        image: rust:latest\n{inputs}        \
         steps:\n          - run: {{ name: Run tests, command: sh src/test.sh }}\n          \
         - run:\n              name: Check for untracked files\n              \
         command: {CLEAN_CHECKOUT}\n"
    )
}

/// The `build` job that uploads the test's cigen as `cigen-bin`, for `cigen_install: {job:
/// build}`.
const BUILD_JOB: &str = "      build:\n        image: rust:latest\n        steps:\n          \
     - run: mkdir -p out && cp prebuilt/cigen out/\n          \
     - uses: actions/upload-artifact@v4\n            with:\n              name: cigen-bin\n              path: out\n";

/// A repository whose config is `config`, generated, with `src/test.sh`, and `prebuilt/`
/// ignored (the build job copies the test's cigen from there).
fn repo_with(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write("src/test.sh", "echo testing\n")
        .write(".gitignore", "prebuilt/\n")
        .generate();
    repo
}

#[test]
fn cigen_state_isnt_an_untracked_file() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: {{ name: Run tests, command: sh src/test.sh }}\n          \
         - run:\n              name: Check for untracked files\n              \
         command: {CLEAN_CHECKOUT}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}

#[test]
fn the_cigen_an_install_job_builds_isnt_an_untracked_file_either() {
    // The jobs after an install job download its build to `$RUNNER_TEMP/cigen/bin`.
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!("provider: github\ncigen_install:\n  job: build\nworkflows:\n  ci:\n    jobs:\n      \
         build:\n        image: rust:latest\n        steps:\n          - run: mkdir -p out && cp prebuilt/cigen out/\n          \
         - uses: actions/upload-artifact@v4\n            with:\n              name: cigen-bin\n              path: out\n      \
         test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: {{ name: Run tests, command: sh src/test.sh }}\n          \
         - run:\n              name: Check for untracked files\n              \
         command: {CLEAN_CHECKOUT}\n"
    ),
    )
    .write("src/test.sh", "echo testing\n")
    // The build job copies the test's cigen from here; it isn't the job's to track.
    .write(".gitignore", "prebuilt/\n")
    .generate();
    let mut sim = simulator(&repo);
    sim.provide_file("prebuilt/cigen", env!("CARGO_BIN_EXE_cigen"));
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}

#[test]
fn a_job_without_inputs_that_downloads_cigen_has_no_untracked_files() {
    // No hash step: the step that prepares the downloaded cigen keeps it out of `git status`.
    let repo = repo_with(&format!(
        "provider: github\ncigen_install:\n  job: build\nworkflows:\n  ci:\n    jobs:\n{BUILD_JOB}{}",
        test_job("")
    ));
    let mut sim = simulator(&repo);
    sim.provide_file("prebuilt/cigen", env!("CARGO_BIN_EXE_cigen"));
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}

#[test]
fn after_a_skipped_run_a_rerun_has_no_untracked_files() {
    // The second run skips and the third, after a change, runs with the restored pass markers in
    // the checkout.
    let repo = repo_with(&format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n{}",
        test_job("'src/**'")
    ));
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    sim.run(WORKFLOW, &push(&sha)).unwrap();
    let skipped = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(skipped.job("test").ran(SKIP_STEP), "{skipped}");
    repo.write("src/test.sh", "echo testing again\n");
    let sha = repo.commit("change");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}

#[test]
fn under_the_planner_a_job_has_no_untracked_files() {
    let repo = repo_with(&format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n{}",
        test_job("'src/**'")
    ));
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}
