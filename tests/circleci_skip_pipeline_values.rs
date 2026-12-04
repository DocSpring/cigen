//! A job that uses a pipeline value (`<< pipeline.parameters.suite >>`) isn't planned:
//! CircleCI fills the value in when it compiles the config, so the same files run differently
//! from one pipeline to the next and the job's hash can't tell. It runs every time, whether it
//! names the value in its own steps or through a command.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    suite:\n      type: string\n      default: quick\n";
/// Fails with `full`.
const RUN: &str =
    "if [ \"$1\" = full ]; then echo 'full suite fails'; exit 1; fi\necho \"$1 suite passes\"\n";

fn run(sim: &mut Simulator, sha: &str, suite: Option<&str>) -> cigen_mockci::PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let mut parameters = serde_json::Map::new();
    if let Some(suite) = suite {
        parameters.insert("suite".into(), suite.into());
    }
    sim.run_circleci_with(&event, parameters)
        .expect("run the pipeline")
}

fn check(repo: &FixtureRepo) {
    repo.write("src/run.sh", RUN).generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());

    let report = run(&mut sim, &sha, None);
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");

    let report = run(&mut sim, &sha, Some("full"));
    assert!(
        report.ran("test"),
        "the quick suite's pass was reused: {report}"
    );
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

#[test]
fn a_job_that_names_a_pipeline_parameter_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG).write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: sh src/run.sh << pipeline.parameters.suite >>\n",
    );
    check(&repo);
}

#[test]
fn a_job_whose_command_names_a_pipeline_parameter_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(
            ".cigen/commands/suite.yml",
            "description: Run the suite\nsteps:\n  - run: sh src/run.sh << pipeline.parameters.suite >>\n",
        )
        .write(
            ".cigen/commands/tests.yml",
            "description: Run the tests\nsteps:\n  - suite\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - tests\n",
        );
    check(&repo);
}
