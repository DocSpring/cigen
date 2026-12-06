//! What `persist_to_workspace` refuses because steps run on the host, and attaching when two
//! jobs that may run at the same time persisted the same file.

use crate::support;

use cigen_mockci::{Outcome, Simulator};
use support::circleci::{push_to, repo_with};

/// A config where `write` runs `setup` in `~/w` and persists `paths`, and `read` attaches the
/// workspace at `~/got` and lists it.
fn config(setup: &str, paths: &str) -> String {
    format!(
        r#"version: 2.1
jobs:
  write:
    docker: [{{ image: cimg/base:current }}]
    working_directory: ~/w
    steps:
      - run: {setup}
      - persist_to_workspace: {{ root: ~/w, paths: [{paths}] }}
  read:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - attach_workspace: {{ at: ~/got }}
      - run: find ~/got | sort
workflows:
  ci:
    jobs: [write, {{ read: {{ requires: [write] }} }}]
"#
    )
}

fn refusal(setup: &str, paths: &str) -> String {
    let (repo, sha) = repo_with(&config(setup, paths));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let result = sim.run_circleci(&push_to("main", &sha));
    format!("{:#}", result.expect_err("persisting should be refused"))
}

#[test]
fn a_path_that_becomes_absolute_is_refused_before_it_touches_the_host() {
    let outside = tempfile::tempdir().unwrap();
    let victim = outside.path().join("victim");
    std::os::unix::fs::symlink("anywhere", &victim).unwrap();
    let error = refusal("echo ready", &format!("'.//{}'", victim.display()));
    assert!(error.contains("empty parts"), "{error}");
    assert!(
        victim.symlink_metadata().unwrap().file_type().is_symlink(),
        "the host's symlink was removed"
    );
}

#[test]
fn reading_through_a_symlink_to_the_host_is_refused() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "host").unwrap();
    let setup = format!("ln -s {} link", outside.path().display());
    for paths in ["link/secret", "link/", "link/."] {
        let error = refusal(&setup, paths);
        assert!(
            error.contains("must stay inside the job"),
            "{paths}: {error}"
        );
    }
}

#[test]
fn a_symlink_itself_is_persisted_as_a_symlink() {
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret"), "host").unwrap();
    let setup = format!("ln -s {} link", outside.path().display());
    let (repo, sha) = repo_with(&config(&setup, "link"));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let read = report.job("read");
    assert_eq!(read.result, Outcome::Success, "{report}");
    assert!(!read.steps[1].log.contains("secret"), "{report}");
}

/// `one` and `two` both persist `marker`; `two` requires `one` when `ordered`.
fn two_writers(ordered: bool) -> String {
    let two = if ordered {
        "{ mark: { name: two, requires: [one] } }"
    } else {
        "{ mark: { name: two } }"
    };
    format!(
        r#"version: 2.1
jobs:
  mark:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - run: mkdir -p "$TMPDIR/ws" && echo "$CIRCLE_JOB" > "$TMPDIR/ws/marker"
      - persist_to_workspace: {{ root: /tmp/ws, paths: [marker] }}
  read:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - attach_workspace: {{ at: /tmp/ws }}
      - run: cat "$TMPDIR/ws/marker"
workflows:
  ci:
    jobs:
      - mark: {{ name: one }}
      - {two}
      - read: {{ requires: [one, two] }}
"#
    )
}

#[test]
fn concurrent_jobs_that_persisted_the_same_file_fail_the_attach() {
    let (repo, sha) = repo_with(&two_writers(false));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let read = report.job("read");
    assert_eq!(read.result, Outcome::Failure, "{report}");
    let log = &read.steps[0].log;
    assert!(
        log.contains("Concurrent upstream jobs persisted the same file"),
        "{report}"
    );
    assert!(log.contains("marker (from `one` and `two`)"), "{report}");
}

#[test]
fn a_downstream_job_overwrites_an_upstream_jobs_file() {
    let (repo, sha) = repo_with(&two_writers(true));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = sim.run_circleci(&push_to("main", &sha)).unwrap();
    let read = report.job("read");
    assert_eq!(read.result, Outcome::Success, "{report}");
    assert!(read.steps[1].log.contains("two"), "{report}");
}
