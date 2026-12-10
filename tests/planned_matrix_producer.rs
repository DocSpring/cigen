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
";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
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
    let repo = fixture();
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
