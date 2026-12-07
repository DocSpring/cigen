//! mockci's CircleCI mode: setup workflows, `continuation/continue` and `continuation/finish`,
//! and pipeline parameters.

use crate::support;

use cigen_mockci::{Outcome, Simulator};
use support::circleci::{log, run};
use support::fixture_repo::FixtureRepo;

/// A setup config whose one job runs `script`, then the steps in `last`.
fn setup(script: &str, last: &str) -> String {
    format!(
        r#"version: 2.1
setup: true
parameters:
  force: {{ type: boolean, default: false }}
orbs:
  continuation: circleci/continuation@1.0.0
jobs:
  setup:
    docker: [{{ image: cimg/base:current }}]
    steps:
      - checkout
      - run:
          name: Plan
          command: |
{script}
{last}
workflows:
  setup:
    jobs: [setup]
"#
    )
}

const CONTINUE: &str = "      - continuation/continue:\n          configuration_path: .circleci/main.yml\n          parameters: params.json\n";

const MAIN: &str = r#"version: 2.1
parameters:
  run_tests: { type: boolean, default: false }
  label: { type: string, default: none }
jobs:
  build:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo "building << pipeline.parameters.label >> at << pipeline.git.branch >>"
  test:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo testing
workflows:
  build:
    jobs: [build]
  test:
    when: << pipeline.parameters.run_tests >>
    jobs: [test]
"#;

fn repo(setup_config: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".circleci/config.yml", setup_config)
        .write(".circleci/main.yml", MAIN);
    let sha = repo.commit("initial");
    (repo, sha)
}

#[test]
fn the_setup_job_continues_with_the_config_and_parameters_it_chooses() {
    let script = "            echo '{\"run_tests\": true, \"label\": \"planned\"}' > params.json";
    let (repo, sha) = repo(&setup(script, CONTINUE));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "feature", &sha);
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert!(
        log(&report, "build").contains("building planned at feature"),
        "{report}"
    );
    assert!(report.ran("test"), "{report}");
    assert_eq!(report.parameters["run_tests"], "true");
}

#[test]
fn a_false_workflow_when_leaves_the_workflow_out() {
    let script = "            echo '{}' > params.json";
    let (repo, sha) = repo(&setup(script, CONTINUE));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert!(log(&report, "build").contains("building none"), "{report}");
    assert!(!report.workflows.contains_key("test"), "{report}");
}

#[test]
fn only_the_setup_workflow_has_a_continuation_key() {
    let script = "            echo \"key=${CIRCLE_CONTINUATION_KEY:-none}\"; echo '{\"run_tests\": true}' > params.json";
    let repo = FixtureRepo::new();
    repo.write(".circleci/config.yml", &setup(script, CONTINUE))
        .write(
            ".circleci/main.yml",
            &MAIN.replace(
                "echo testing",
                "echo \"key=${CIRCLE_CONTINUATION_KEY:-none}\"",
            ),
        );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert!(
        log(&report, "setup").contains("key=mockci-continuation-"),
        "{report}"
    );
    assert!(log(&report, "test").contains("key=none"), "{report}");
}

#[test]
fn a_pipeline_continues_once() {
    let script = "            echo '{}' > params.json";
    let twice = format!("{CONTINUE}{CONTINUE}");
    let (repo, sha) = repo(&setup(script, &twice));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    let setup = report.job("setup");
    assert_eq!(setup.result, Outcome::Failure, "{report}");
    assert!(
        log(&report, "setup").contains("already been continued"),
        "{report}"
    );
    assert!(
        report.ran("build"),
        "the first continuation stands: {report}"
    );
}

#[test]
fn finish_ends_the_pipeline_without_running_anything() {
    let finish = "      - continuation/finish\n";
    let (repo, sha) = repo(&setup("            echo planned", finish));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert!(report.finished, "{report}");
    assert!(report.workflows.is_empty(), "{report}");
}

#[test]
fn the_continue_api_refuses_undeclared_or_mistyped_parameters() {
    for params in ["{\"unknown\": 1}", "{\"run_tests\": \"yes\"}", "not json"] {
        let script = format!("            echo '{params}' > params.json");
        let (repo, sha) = repo(&setup(&script, CONTINUE));
        let mut sim = Simulator::new(repo.path()).unwrap();
        let report = run(&mut sim, "main", &sha);
        assert_eq!(
            report.job("setup").result,
            Outcome::Failure,
            "{params}: {report}"
        );
        assert!(report.workflows.is_empty(), "{params}: {report}");
    }
}

#[test]
fn a_job_outside_a_setup_workflow_cant_continue() {
    let config = format!(
        "version: 2.1\norbs:\n  continuation: circleci/continuation@1.0.0\njobs:\n  plain:\n    docker: [{{ image: cimg/base:current }}]\n    steps:\n      - checkout\n{CONTINUE}workflows:\n  ci:\n    jobs: [plain]\n"
    );
    let (repo, sha) = repo(&config);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    assert!(
        log(&report, "plain").contains("CIRCLE_CONTINUATION_KEY is required"),
        "{report}"
    );
}
