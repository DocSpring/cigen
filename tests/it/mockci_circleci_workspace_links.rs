//! Symlinks in CircleCI workspaces: a persisted symlink attaches as a symlink, and attaching
//! never writes through a symlink to outside the job: it replaces a link in its way, and refuses
//! a destination that leaves the job.

use crate::support;

use cigen_mockci::{Outcome, Simulator};
use support::circleci::{push_to, repo_with};

/// A config where `write` persists `~/w/stored` and `read` runs `setup`, attaches the workspace
/// at `at` and lists what `stored/link` points to.
fn config(setup: &str, at: &str) -> String {
    format!(
        r#"version: 2.1
jobs:
  write:
    docker: [{{ image: cimg/base:current }}]
    working_directory: ~/w
    steps:
      - run: mkdir -p stored/real && echo kept > stored/real/file && ln -s real stored/link
      - persist_to_workspace: {{ root: ~/w, paths: [stored] }}
  read:
    docker: [{{ image: cimg/base:current }}]
    working_directory: ~/w
    steps:
      - run: {setup}
      - attach_workspace: {{ at: {at} }}
      - run: readlink stored/link && cat stored/link/file
workflows:
  ci:
    jobs: [write, {{ read: {{ requires: [write] }} }}]
"#
    )
}

#[test]
fn a_persisted_symlink_attaches_as_a_symlink() {
    let (repo, sha) = repo_with(&config("echo ready", "~/w"));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let read = report.job("read");
    assert_eq!(read.result, Outcome::Success, "{report}");
    let log: String = read.steps.iter().map(|step| step.log.as_str()).collect();
    assert!(log.contains("real\nkept"), "{report}");
}

#[test]
fn attaching_replaces_a_symlink_instead_of_writing_through_it() {
    let outside = tempfile::tempdir().unwrap();
    let setup = format!("ln -s {} stored", outside.path().display());
    let (repo, sha) = repo_with(&config(&setup, "~/w"));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    assert!(
        !outside.path().join("real").exists(),
        "attaching wrote to the host"
    );
    assert_eq!(report.job("read").result, Outcome::Success, "{report}");
}

#[test]
fn attaching_at_a_symlink_that_leaves_the_job_is_refused() {
    let outside = tempfile::tempdir().unwrap();
    let setup = format!("ln -s {} out", outside.path().display());
    let (repo, sha) = repo_with(&config(&setup, "~/w/out"));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let result = sim.run_circleci(&push_to("main", &sha));
    assert!(
        !outside.path().join("stored").exists(),
        "attaching wrote to the host"
    );
    let error = format!("{:#}", result.expect_err("attaching should be refused"));
    assert!(error.contains("must stay inside the job"), "{error}");
}
