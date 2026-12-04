//! Helpers for running hand-written CircleCI configs in mockci's CircleCI mode.

use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Event, PipelineReport, Simulator};

/// A repository holding `config` as `.circleci/config.yml`, committed on `main`.
pub fn repo_with(config: &str) -> (FixtureRepo, String) {
    let repo = FixtureRepo::new();
    repo.write(".circleci/config.yml", config);
    let sha = repo.commit("initial");
    (repo, sha)
}

pub fn push_to(branch: &str, sha: &str) -> Event {
    Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    }
}

/// Runs the pipeline for a push to `branch`.
pub fn run(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    sim.run_circleci(&push_to(branch, sha))
        .expect("run the pipeline")
}

/// The logs of every step of `job`, joined.
pub fn log(report: &PipelineReport, job: &str) -> String {
    report
        .job(job)
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

/// One job that restores `keys`, prints what it found, and saves `stored` under `save_key`.
pub fn cache_config(keys: &str, save_key: &str) -> String {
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
