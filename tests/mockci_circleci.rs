//! mockci's CircleCI mode with hand-written configs: jobs, steps and the cache.
//! `tests/mockci_circleci_setup.rs` covers setup workflows and continuation.

mod support;

use cigen_mockci::{Outcome, Simulator};
use support::circleci::{log, push_to, repo_with, run};

const JOBS: &str = r#"version: 2.1
commands:
  greet:
    parameters:
      who: { type: string, default: world }
    steps:
      - run: echo "hello << parameters.who >>"
jobs:
  build:
    docker: [{ image: cimg/base:current }]
    environment: { LEVEL: job }
    steps:
      - checkout
      - run:
          name: Export
          command: echo 'export FROM_BASH_ENV=yes' >> "$BASH_ENV"
      - run:
          name: Read
          command: echo "bash env $FROM_BASH_ENV, level $LEVEL, branch $CIRCLE_BRANCH, in $(basename "$PWD")"
      - greet: { who: mockci }
      - greet
  test:
    docker: [{ image: cimg/base:current }]
    steps:
      - run:
          name: Fail
          command: exit 3
      - run:
          name: After a failure
          command: echo never
      - run:
          name: Always
          command: echo always
          when: always
      - run:
          name: On failure
          command: echo cleaning up
          when: on_fail
  deploy:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo deploying
workflows:
  ci:
    jobs:
      - build
      - test:
          requires: [build]
      - deploy:
          requires: [test]
"#;

#[test]
fn steps_share_bash_env_and_commands_expand_with_their_parameters() {
    let (repo, sha) = repo_with(JOBS);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let build = report.job("build");
    assert_eq!(build.result, Outcome::Success, "{report}");
    assert!(
        log(&report, "build").contains("bash env yes, level job, branch main, in project"),
        "{report}"
    );
    assert!(log(&report, "build").contains("hello mockci"), "{report}");
    assert!(log(&report, "build").contains("hello world"), "{report}");
}

#[test]
fn a_failed_step_fails_the_job_and_blocks_the_jobs_that_require_it() {
    let (repo, sha) = repo_with(JOBS);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let test = report.job("test");
    assert_eq!(test.result, Outcome::Failure, "{report}");
    let names: Vec<_> = test.steps.iter().map(|step| step.name.as_str()).collect();
    assert_eq!(names, ["Fail", "Always", "On failure"], "{report}");
    assert!(!report.ran("deploy"), "{report}");
    assert_eq!(report.conclusion(), Outcome::Failure);
}

#[test]
fn circleci_step_halt_ends_the_job_as_a_success() {
    let config = "version: 2.1\njobs:\n  only:\n    docker: [{ image: cimg/base:current }]\n    steps:\n      - run:\n          name: Halt\n          command: circleci step halt\n      - run:\n          name: Never\n          command: exit 1\nworkflows:\n  ci:\n    jobs: [only]\n";
    let (repo, sha) = repo_with(config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let job = report.job("only");
    assert_eq!(job.result, Outcome::Success, "{report}");
    assert_eq!(job.steps.len(), 1, "{report}");
}

/// One job that restores `keys`, prints what it found, and saves `stored` under `save_key`.
fn cache_config(keys: &str, save_key: &str) -> String {
    format!(
        r#"version: 2.1
jobs:
  cache:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - checkout
      - restore_cache:
          keys: {keys}
      - run:
          name: Show
          command: cat ~/stored/value 2>/dev/null || echo nothing
      - run:
          name: Write
          command: mkdir -p ~/stored && cat lock > ~/stored/value
      - save_cache:
          key: {save_key}
          paths: [~/stored]
workflows:
  ci:
    jobs: [cache]
"#
    )
}

#[test]
fn the_cache_is_shared_across_branches_immutable_and_gone_after_15_days() {
    let config = cache_config(
        r#"['v1-{{ checksum "lock" }}']"#,
        r#"v1-{{ checksum "lock" }}"#,
    );
    let repo = support::fixture_repo::FixtureRepo::new();
    repo.write(".circleci/config.yml", &config)
        .write("lock", "lock one\n");
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();

    let first = run(&mut sim, "main", &sha);
    assert!(log(&first, "cache").contains("nothing"), "{first}");
    let saved = &first.job("cache").cache_events[1];
    assert_eq!(saved.key, "v1-lXLILRBXMA4lm0dbxR9f6ag4KJwHLUQaAtAuWh1EhsI=");
    assert_eq!(saved.result, "saved");

    let other_branch = run(&mut sim, "feature", &sha);
    assert!(
        log(&other_branch, "cache").contains("lock one"),
        "{other_branch}"
    );
    assert_eq!(other_branch.job("cache").cache_events[1].result, "exists");

    sim.advance_days(15);
    let expired = run(&mut sim, "main", &sha);
    assert!(log(&expired, "cache").contains("nothing"), "{expired}");
}

#[test]
fn restore_keys_match_as_prefixes_in_order_newest_first() {
    let repo = support::fixture_repo::FixtureRepo::new();
    let config = cache_config(
        "['v1-{{ .Branch }}-', 'v1-']",
        "v1-{{ .Branch }}-{{ .Revision }}",
    );
    repo.write(".circleci/config.yml", &config)
        .write("lock", "first\n");
    let first = repo.commit("first");
    repo.write("lock", "second\n");
    let second = repo.commit("second");
    let mut sim = Simulator::new(repo.path()).unwrap();

    run(&mut sim, "main", &first);
    sim.advance_days(1);
    run(&mut sim, "main", &second);
    let feature = run(&mut sim, "feature", &first);
    assert!(
        log(&feature, "cache").contains("second"),
        "newest `v1-` match: {feature}"
    );
    sim.advance_days(1);
    run(&mut sim, "other", &second);
    let back = run(&mut sim, "feature", &first);
    assert!(
        log(&back, "cache").contains("first"),
        "the first key matches: {back}"
    );
}

#[test]
fn what_mockci_cant_model_is_an_error() {
    let cases = [
        (
            "version: 2.1\nexecutors: {}\n",
            "unknown top-level key `executors`",
        ),
        (
            "version: 2.1\norbs:\n  node: circleci/node@1.0.0\n",
            "mockci runs only",
        ),
        (
            &cache_config("['a']", "a")
                .replace("cat lock", "echo value")
                .replace("[~/stored]", "[/var/stored]"),
            "absolute path `/var/stored`",
        ),
    ];
    for (config, expected) in cases {
        let (repo, sha) = repo_with(config);
        let mut sim = Simulator::new(repo.path()).unwrap();
        let error = sim
            .run_circleci(&push_to("main", &sha))
            .map(|report| report.to_string())
            .unwrap_err();
        assert!(format!("{error:#}").contains(expected), "{error:#}");
    }
}

const REQUIRES: &str = r#"version: 2.1
jobs:
  pass:
    docker: [{ image: cimg/base:current }]
    steps: [{ run: "true" }]
  fail:
    docker: [{ image: cimg/base:current }]
    steps: [{ run: "false" }]
workflows:
  ci:
    jobs:
      - fail
      - pass: { name: after-fail, requires: [fail] }
      - pass: { name: on-failure, requires: [{ fail: failed }] }
      - pass: { name: gate, requires: [{ fail: terminal }, { after-fail: terminal }] }
      - pass: { name: not-run-only, requires: [{ after-fail: not_run }] }
      - pass: { name: main-only, filters: { branches: { only: main } } }
      - pass: { name: needs-main-only, requires: [main-only] }
"#;

#[test]
fn requires_can_name_statuses_and_a_blocked_job_ends_not_run() {
    let (repo, sha) = repo_with(REQUIRES);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert!(!report.ran("after-fail"), "{report}");
    assert!(report.ran("on-failure"), "{report}");
    assert!(
        report.ran("gate"),
        "terminal includes failed and not_run: {report}"
    );
    assert!(report.ran("not-run-only"), "{report}");
}

#[test]
fn a_required_job_the_branch_filters_leave_out_is_ignored() {
    let (repo, sha) = repo_with(REQUIRES);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "feature", &sha);
    assert!(
        !report.workflows["ci"].jobs.contains_key("main-only"),
        "{report}"
    );
    assert!(report.ran("needs-main-only"), "{report}");
}

#[test]
fn each_job_has_its_own_tmp_and_caches_under_it_restore_there() {
    let config = r#"version: 2.1
jobs:
  write:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: mkdir -p "$TMPDIR/marks" && echo one > "$TMPDIR/marks/write"
      - save_cache:
          key: marks-{{ checksum "/tmp/marks/write" }}
          paths: [/tmp/marks]
  read:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: test ! -e "$TMPDIR/marks"
      - restore_cache:
          keys: [marks-]
      - run: cat "$TMPDIR/marks/write"
workflows:
  ci:
    jobs:
      - write
      - read: { requires: [write] }
"#;
    let (repo, sha) = repo_with(config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert_eq!(report.job("read").result, Outcome::Success, "{report}");
    assert!(log(&report, "read").contains("one"), "{report}");
}
