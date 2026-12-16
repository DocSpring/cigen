//! mockci's CircleCI approvals: approved as the workflow reaches them, unless a test holds one
//! (`Simulator::hold_approval`). A held approval leaves every job behind it unrun, whatever
//! statuses its `requires` name.

mod support;

use cigen_mockci::{Outcome, Simulator};
use support::circleci::{log, repo_with, run};

const CONFIG: &str = r#"version: 2.1
jobs:
  build:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo building
  deploy:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo deploying
  report:
    docker: [{ image: cimg/base:current }]
    steps:
      - run: echo reporting
workflows:
  ci:
    jobs:
      - build
      - hold:
          type: approval
          requires: [build]
      - deploy:
          requires: [hold]
      - report:
          requires: [{ deploy: terminal }, { build: terminal }]
"#;

#[test]
fn an_approval_is_approved_unless_held() {
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = Simulator::new(repo.path()).unwrap();
    let report = run(&mut sim, "main", &sha);
    for job in ["build", "hold", "deploy", "report"] {
        assert_eq!(report.job(job).result, Outcome::Success, "{job}\n{report}");
    }
    assert!(log(&report, "hold").contains("approved"), "{report}");
}

/// `deploy` requires `hold`; `report` requires `deploy` with `terminal`, which a held approval
/// never reaches either.
#[test]
fn a_held_approval_leaves_every_job_behind_it_unrun() {
    let (repo, sha) = repo_with(CONFIG);
    let mut sim = Simulator::new(repo.path()).unwrap();
    sim.hold_approval("hold");
    let report = run(&mut sim, "main", &sha);
    assert_eq!(report.job("build").result, Outcome::Success, "{report}");
    for job in ["hold", "deploy", "report"] {
        assert!(!report.ran(job), "{job}\n{report}");
    }
    assert!(log(&report, "hold").contains("on hold"), "{report}");
    assert!(
        log(&report, "report").contains("waiting for `deploy`, which is on hold"),
        "{report}"
    );
}

#[test]
fn a_workflow_job_type_other_than_approval_is_refused() {
    let (repo, sha) = repo_with(&CONFIG.replace("type: approval", "type: build"));
    let mut sim = Simulator::new(repo.path()).unwrap();
    let error = sim
        .run_circleci(&support::circleci::push_to("main", &sha))
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("`type` must be `approval`, found `build`"),
        "{error:#}"
    );
}
