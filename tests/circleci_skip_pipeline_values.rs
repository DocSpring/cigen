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
    run_with(sim, sha, "suite", suite)
}

/// A push to `main`, with the pipeline parameter `name` set to `value` if given.
fn run_with(
    sim: &mut Simulator,
    sha: &str,
    name: &str,
    value: Option<&str>,
) -> cigen_mockci::PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let mut parameters = serde_json::Map::new();
    if let Some(value) = value {
        parameters.insert(name.into(), value.into());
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

/// A job that needs a pipeline-value job may use what it made: `produce` writes the parameter
/// to the workspace and `consume` checks it. `consume`'s hash can't see the value either, so it
/// isn't planned: a pass with `good` mustn't skip a run with `bad`.
#[test]
fn a_job_that_needs_a_pipeline_value_job_always_runs() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    target:\n      type: string\n      default: good\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/produce.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: mkdir -p \"${TMPDIR:-/tmp}/ws\" && echo '<< pipeline.parameters.target >>' > \"${TMPDIR:-/tmp}/ws/target\"\n  - persist_to_workspace:\n      root: /tmp/ws\n      paths: [target]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/consume.yml",
        "image: cimg/base:current\nneeds: produce\ninputs: [\"src/**/*\"]\nsteps:\n  - attach_workspace:\n      at: /tmp/ws\n  - run: test \"$(cat \"${TMPDIR:-/tmp}/ws/target\")\" = good\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());

    let report = run_with(&mut sim, &sha, "target", None);
    assert_eq!(report.job("consume").result, Outcome::Success, "{report}");

    let report = run_with(&mut sim, &sha, "target", Some("bad"));
    assert!(
        report.ran("consume"),
        "consume's pass with `good` was reused: {report}"
    );
    assert_eq!(report.job("consume").result, Outcome::Failure, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Failure,
        "{report}"
    );
}

/// The steps a job runs as in `.circleci/main.yml`, as YAML text.
fn main_job(repo: &FixtureRepo, job: &str) -> String {
    let main: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap(),
    )
    .unwrap();
    serde_yaml::to_string(&main["jobs"][job]).unwrap()
}

/// A pipeline value anywhere in the job's definition (its image, a service's image) changes
/// what runs with the same files, so the job isn't planned: it gets no hash step.
#[test]
fn a_job_whose_images_use_a_pipeline_value_isnt_planned() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    tag:\n      type: string\n      default: current\nservices:\n  db:\n    image: \"postgres:<< pipeline.parameters.tag >>\"\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/image.yml",
        "image: \"cimg/base:<< pipeline.parameters.tag >>\"\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo image\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/service.yml",
        "image: cimg/base:current\nservices: [db]\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo service\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/plain.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo plain\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["image", "service"] {
        let definition = main_job(&repo, job);
        assert!(!definition.contains("cigen hash"), "{job}: {definition}");
    }
    assert!(main_job(&repo, "plain").contains("cigen hash"));
}
