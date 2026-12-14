//! #608: under `skip: planner`, a planned job that runs GitHub's own matrix still checks each
//! entry's pass in the job. When the plan runs it because a job that downloads its artifact
//! runs, an entry that skipped its steps would upload nothing, and the download would fail. So
//! the entries look their pass up only when no such downloader runs: they run in full for one.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

const CONFIG: &str = "provider: github
workflows:
  ci:
    skip: planner
    jobs:
      build:
        image: ubuntu-latest
        inputs: ['build/**']
        github:
          strategy:
            matrix:
              os: [linux, mac]
        steps:
          - run: mkdir -p out && cp build/run.sh out/
          - uses: actions/upload-artifact@v4
            with:
              name: build-${{ matrix.os }}
              path: out/
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        needs: [build]
        steps:
          - uses: actions/download-artifact@v4
            with:
              name: build-linux
              path: out
          - run: sh out/run.sh
          - name: Run tests
            run: sh src/check.sh
      lint:
        image: ubuntu-latest
        inputs: ['lint/**']
        needs: [build]
        steps:
          - run: sh lint/check.sh
";

/// `test` downloads through a command, with `continue-on-error`: it may pass having downloaded
/// nothing, so the entries must run in full for it too (#617 review).
const COMMAND: &str = "steps:
  - uses: actions/download-artifact@v4
    continue-on-error: true
    with:
      name: build-linux
      path: out
";

fn fixture(config: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", config)
        .write(".cigen/commands/fetch.yml", COMMAND)
        .write("lint/check.sh", "echo lint\n")
        .write("build/run.sh", "echo build\n")
        .write("src/check.sh", "echo checked\n")
        .write("README.md", "first\n")
        .generate();
    repo
}

/// Whether each entry of `build` skipped its steps on its own pass.
fn build_skipped(run: &RunReport) -> Vec<bool> {
    (run.job("build").entries.iter())
        .map(|entry| {
            (entry.steps.iter())
                .any(|step| step.name == SKIP_STEP && step.outcome == Outcome::Success)
        })
        .collect()
}

fn tested(run: &RunReport) -> bool {
    let test = run.job("test");
    test.result == Outcome::Success
        && (test.steps.iter())
            .any(|step| step.name == TEST_STEP && step.outcome == Outcome::Success)
}

#[test]
fn a_planned_matrix_runs_in_full_for_a_downloader_the_plan_runs() {
    let repo = fixture(CONFIG);
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tested(&run), "{run}");

    // Only the downloader's input changes: the plan runs `build` for it, and its entries, which
    // passed on the first run, must upload again.
    repo.write("src/check.sh", "echo checked again\n");
    let run = sim.run(WORKFLOW, &push(&repo.commit("src only"))).unwrap();
    assert_eq!(build_skipped(&run), [false, false], "{run}");
    assert!(tested(&run), "{run}");

    // Nothing either job reads: both skip by the plan.
    repo.write("README.md", "second\n");
    let run = sim.run(WORKFLOW, &push(&repo.commit("readme"))).unwrap();
    assert_eq!(run.job("test").result, Outcome::Skipped, "{run}");
    assert_eq!(run.job("build").result, Outcome::Skipped, "{run}");
}

#[test]
fn a_download_in_a_command_counts_too() {
    let config = CONFIG.replace(
        "          - uses: actions/download-artifact@v4\n            with:\n              name: build-linux\n              path: out\n",
        "          - fetch\n",
    );
    assert_ne!(config, CONFIG);
    let repo = fixture(&config);
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tested(&run), "{run}");
    repo.write("src/check.sh", "echo checked again\n");
    let run = sim.run(WORKFLOW, &push(&repo.commit("src only"))).unwrap();
    assert_eq!(build_skipped(&run), [false, false], "{run}");
    assert!(tested(&run), "{run}");
}

/// When the plan runs the matrix only for a job that downloads nothing, its entries skip their
/// steps on their pass, as before.
#[test]
fn the_entries_skip_when_no_downloader_runs() {
    let repo = fixture(CONFIG);
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tested(&run), "{run}");
    repo.write("lint/check.sh", "echo linted\n");
    let run = sim.run(WORKFLOW, &push(&repo.commit("lint only"))).unwrap();
    assert_eq!(run.job("test").result, Outcome::Skipped, "{run}");
    assert_eq!(run.job("lint").result, Outcome::Success, "{run}");
    assert_eq!(build_skipped(&run), [true, true], "{run}");
}

/// The entries' lookup waits on the downloaders' plans only for a matrix that may upload.
#[test]
fn a_matrix_that_uploads_nothing_looks_up_as_before() {
    let workflow = |repo: &FixtureRepo| {
        std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap()
    };
    let planned = workflow(&fixture(CONFIG));
    let condition = format!(
        "outputs.{} == 'skip'",
        support::planner_steps::plan_output(&planned, "plan", "test")
    );
    let condition = condition.as_str();
    assert!(planned.contains(condition));
    // With no upload, `test`'s download is a write cigen can't list (#579): set aside here, as
    // the producer's lookup is what's checked.
    let silent = CONFIG
        .replace("uses: actions/upload-artifact@v4", "uses: actions/cache@v4")
        .replace(
            "        needs: [build]\n        steps:\n          - uses: actions/download-artifact@v4",
            "        needs: [build]\n        strict_inputs: false\n        steps:\n          - uses: actions/download-artifact@v4",
        );
    assert!(silent.contains("strict_inputs"));
    assert!(!workflow(&fixture(&silent)).contains(condition));
}
