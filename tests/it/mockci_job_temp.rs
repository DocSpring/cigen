//! A job's temporary directory lasts as long as the job, as on a runner: GitHub empties
//! `RUNNER_TEMP` after every job, and a CircleCI job's container takes its `/tmp` with it. Each
//! job that installs cigen unpacks a release there, so a simulator that kept them for every run
//! filled a small `/tmp`.

use crate::support;

use cigen_mockci::{Event, Simulator};
use support::circleci::{log, repo_with, run};
use support::fixture_repo::FixtureRepo;

const WORKFLOW: &str = ".github/workflows/ci.yml";

/// The directory a step printed as `temp: <path>`.
fn printed_temp(log: &str) -> std::path::PathBuf {
    let line = log
        .lines()
        .find_map(|line| line.strip_prefix("temp: "))
        .unwrap_or_else(|| panic!("no `temp:` line in\n{log}"));
    line.trim().into()
}

#[test]
fn github_empties_runner_temp_when_the_job_ends() {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - name: Write\n        run: mkdir -p \"$RUNNER_TEMP/cigen\" && echo built > \"$RUNNER_TEMP/cigen/bin\"\n      - name: Read\n        run: |\n          cat \"$RUNNER_TEMP/cigen/bin\"\n          echo \"temp: $RUNNER_TEMP\"\n      - name: Fail\n        run: exit 1\n",
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim
        .run(
            WORKFLOW,
            &Event::Push {
                branch: "main".into(),
                sha,
            },
        )
        .unwrap();

    let log = &report.job("test").step("Read").log;
    assert!(
        log.contains("built"),
        "a later step sees the file\n{report}"
    );
    let temp = printed_temp(log);
    assert!(
        !temp.exists(),
        "{} outlived its job, which failed\n{report}",
        temp.display()
    );
}

#[test]
fn circleci_removes_the_jobs_tmp_when_the_job_ends() {
    let (repo, sha) = repo_with(
        r#"version: 2.1
jobs:
  test:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: mkdir -p "$TMPDIR/cigen" && echo built > "$TMPDIR/cigen/bin"
      - run: |
          cat "$TMPDIR/cigen/bin"
          echo "temp: $TMPDIR"
      - run: exit 1
workflows:
  ci:
    jobs: [test]
"#,
    );
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);

    let log = log(&report, "test");
    assert!(
        log.contains("built"),
        "a later step sees the file\n{report}"
    );
    let temp = printed_temp(&log);
    assert!(
        !temp.exists(),
        "{} outlived its job, which failed\n{report}",
        temp.display()
    );
}
