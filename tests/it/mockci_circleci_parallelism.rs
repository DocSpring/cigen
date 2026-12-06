//! mockci's CircleCI mode: a job with `parallelism` runs its steps once per container, and a
//! `save_cache` that fails partway stores nothing.

use crate::support;

use cigen_mockci::Outcome;
use support::circleci::{repo_with, run};

/// `split` runs in three containers; `fail_on` names a container whose step fails (none if
/// it's out of range). `after` requires `split`.
fn parallel_config(fail_on: u32) -> String {
    format!(
        r#"version: 2.1
jobs:
  split:
    docker: [{{ image: cimg/base:current }}]
    parallelism: 3
    steps:
      - run:
          name: Shard
          command: |
            echo "node $CIRCLE_NODE_INDEX of $CIRCLE_NODE_TOTAL, tmp $(ls "${{TMPDIR:-/tmp}}" | wc -l | tr -d ' ')"
            touch "${{TMPDIR:-/tmp}}/mine"
            [ "$CIRCLE_NODE_INDEX" != {fail_on} ]
  after:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - run: echo "after, node $CIRCLE_NODE_INDEX of $CIRCLE_NODE_TOTAL"
workflows:
  ci:
    jobs:
      - split
      - after:
          requires: [split]
"#
    )
}

#[test]
fn each_container_runs_every_step_with_its_own_index_and_tmp() {
    let (repo, sha) = repo_with(&parallel_config(99));
    let mut sim = cigen_mockci::Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let split = report.job("split");
    assert_eq!(split.result, Outcome::Success, "{report}");
    for index in 0..3 {
        let step = split.step(&format!("Shard (node {index})"));
        // Each container starts with an empty /tmp of its own.
        assert!(
            step.log.contains(&format!("node {index} of 3, tmp 0")),
            "{report}"
        );
    }
    assert_eq!(split.steps.len(), 3, "{report}");
    let after = report.job("after");
    assert!(
        after.steps[0].log.contains("after, node 0 of 1"),
        "a job without parallelism is node 0 of 1: {report}"
    );
}

#[test]
fn one_failed_container_fails_the_job_and_blocks_what_requires_it() {
    let (repo, sha) = repo_with(&parallel_config(1));
    let mut sim = cigen_mockci::Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let split = report.job("split");
    assert_eq!(split.result, Outcome::Failure, "{report}");
    assert_eq!(split.step("Shard (node 0)").outcome, Outcome::Success);
    assert_eq!(split.step("Shard (node 1)").outcome, Outcome::Failure);
    assert_eq!(split.step("Shard (node 2)").outcome, Outcome::Success);
    assert!(!report.ran("after"), "{report}");
}

#[test]
fn parallelism_must_be_a_whole_number_from_one() {
    for value in ["0", "two"] {
        let config =
            parallel_config(99).replace("parallelism: 3", &format!("parallelism: {value}"));
        let (repo, sha) = repo_with(&config);
        let mut sim = cigen_mockci::Simulator::new(repo.path()).unwrap();
        let error = sim
            .run_circleci(&support::circleci::push_to("main", &sha))
            .expect_err("an invalid parallelism");
        assert!(format!("{error:#}").contains("parallelism"), "{error:#}");
    }
}

/// `save` writes `~/stored/a` and a FIFO `~/stored/b`, which mockci refuses to copy (even as
/// root), then saves `~/stored`; `load` restores it.
const PARTIAL_SAVE: &str = r#"version: 2.1
jobs:
  save:
    docker: [{ image: cimg/base:current }]
    steps:
      - run:
          name: Write
          command: mkdir -p ~/stored && echo a > ~/stored/a && mkfifo ~/stored/b
      - save_cache:
          key: partial
          paths: [~/stored]
  load:
    docker: [{ image: cimg/base:current }]
    steps:
      - restore_cache:
          keys: [partial]
      - run:
          name: Show
          command: ls ~/stored 2>/dev/null || echo nothing
workflows:
  ci:
    jobs:
      - save
      - load:
          requires: [{ save: [success, failed] }]
"#;

#[test]
fn a_save_that_fails_partway_stores_nothing() {
    let (repo, sha) = repo_with(PARTIAL_SAVE);
    let mut sim = cigen_mockci::Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let save = report.job("save");
    assert_eq!(save.result, Outcome::Failure, "{report}");
    assert!(
        save.step("Saving cache").log.contains("nothing was stored"),
        "{report}"
    );
    assert_eq!(save.cache_events[0].result, "failed", "{report}");
    let load = report.job("load");
    assert_eq!(load.cache_events[0].result, "miss", "{report}");
    assert!(load.step("Show").log.contains("nothing"), "{report}");
}
