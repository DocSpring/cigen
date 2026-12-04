//! Symlinks in cached directories, in both of mockci's modes: they're cached as symlinks, and a
//! restore never writes through a symlink to outside the job. pnpm's `node_modules` is full of
//! directory symlinks; following one used to recurse until the stack overflowed.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::circleci::{push_to, repo_with};
use support::fixture_repo::FixtureRepo;

/// Makes `stored/real/file` and `stored/link -> real`, then lists what `link` points to.
const MAKE: &str =
    "mkdir -p stored/real && echo cached > stored/real/file && ln -s real stored/link";
const SHOW: &str = "readlink stored/link && cat stored/link/file";

#[test]
fn github_caches_a_directory_symlink_as_a_symlink() {
    let workflow = format!(
        r#"on: push
jobs:
  write:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - run: {MAKE}
      - uses: actions/cache@v4
        with: {{ path: stored, key: links }}
  read:
    needs: write
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
      - uses: actions/cache@v4
        with: {{ path: stored, key: links }}
      - run: {SHOW}
"#
    );
    let repo = FixtureRepo::new();
    repo.write(".github/workflows/ci.yml", &workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    let run = sim.run(".github/workflows/ci.yml", &event).unwrap();
    let read = run.job("read");
    assert_eq!(read.result, Outcome::Success, "{run}");
    let log: String = read.steps.iter().map(|step| step.log.as_str()).collect();
    assert!(log.contains("real\ncached"), "{run}");
}

fn circleci(steps_write: &str, steps_read: &str) -> String {
    format!(
        r#"version: 2.1
jobs:
  write:
    docker: [{{ image: cimg/base:current }}]
    working_directory: ~/w
    steps:
{steps_write}      - save_cache: {{ key: links, paths: [~/w/stored] }}
  read:
    docker: [{{ image: cimg/base:current }}]
    working_directory: ~/w
    steps:
{steps_read}      - restore_cache: {{ keys: [links] }}
      - run: {SHOW}
workflows:
  ci:
    jobs: [write, {{ read: {{ requires: [write] }} }}]
"#
    )
}

#[test]
fn circleci_caches_a_directory_symlink_as_a_symlink() {
    let config = circleci(&format!("      - run: {MAKE}\n"), "");
    let (repo, sha) = repo_with(&config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let read = report.job("read");
    assert_eq!(read.result, Outcome::Success, "{report}");
    let log: String = read.steps.iter().map(|step| step.log.as_str()).collect();
    assert!(log.contains("real\ncached"), "{report}");
}

#[test]
fn a_restored_directory_replaces_a_symlink_instead_of_writing_through_it() {
    let outside = tempfile::tempdir().unwrap();
    let config = circleci(
        &format!("      - run: {MAKE}\n"),
        &format!(
            "      - run: mkdir -p stored && ln -s {} stored/real\n",
            outside.path().display()
        ),
    );
    let (repo, sha) = repo_with(&config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    assert!(
        !outside.path().join("file").exists(),
        "the restore wrote to the host"
    );
    assert_eq!(report.job("read").result, Outcome::Success, "{report}");
}

#[test]
fn a_restore_to_a_symlink_that_leaves_the_job_is_refused() {
    let outside = tempfile::tempdir().unwrap();
    let config = circleci(
        &format!("      - run: {MAKE}\n"),
        &format!("      - run: ln -s {} stored\n", outside.path().display()),
    );
    let (repo, sha) = repo_with(&config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let result = sim.run_circleci(&push_to("main", &sha));
    assert!(
        !outside.path().join("real").exists(),
        "the restore wrote to the host"
    );
    let error = format!("{:#}", result.expect_err("the restore should be refused"));
    assert!(error.contains("must stay inside the job"), "{error}");
}
