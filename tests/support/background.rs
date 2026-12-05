//! Runs a one-job workflow's steps in mockci, for the background step tests.

use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Event, Outcome, RunReport, Simulator};

pub const WORKFLOW: &str = ".github/workflows/ci.yml";

pub fn run(steps: &str) -> RunReport {
    run_with(steps, |_| {})
}

pub fn run_with(steps: &str, prepare: impl FnOnce(&mut Simulator)) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write(
        WORKFLOW,
        &format!("on: push\njobs:\n  job:\n    runs-on: ubuntu-latest\n    steps:\n{steps}"),
    );
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    prepare(&mut sim);
    sim.run(
        WORKFLOW,
        &Event::Push {
            branch: "main".into(),
            sha,
        },
    )
    .unwrap()
}

pub fn steps(run: &RunReport) -> Vec<(String, Outcome)> {
    run.job("job")
        .steps
        .iter()
        .map(|step| (step.name.clone(), step.conclusion))
        .collect()
}

pub fn step(name: &str, outcome: Outcome) -> (String, Outcome) {
    (name.to_string(), outcome)
}
