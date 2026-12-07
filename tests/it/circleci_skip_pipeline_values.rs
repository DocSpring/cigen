//! A job that uses a pipeline value (`<< pipeline.parameters.suite >>`) skips on a pass with the
//! same value and reruns with another: the job's hash step and the setup job's plan both pass
//! the values it uses to `cigen hash --pipeline-value`, so each value has its own hash. A job
//! that needs it changes with it. A job the scanner can't vouch for (`pipeline.number`, an orb
//! step) always runs, and so does every job that needs it.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    suite:\n      type: string\n      default: quick\n    flag:\n      type: boolean\n      default: false\n    count:\n      type: integer\n      default: 1\n";
/// Fails with `full`.
const RUN: &str =
    "if [ \"$1\" = full ]; then echo 'full suite fails'; exit 1; fi\necho \"$1 suite passes\"\n";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

/// A push to `branch`, with these pipeline parameters.
fn run_on(
    sim: &mut Simulator,
    branch: &str,
    sha: &str,
    given: serde_json::Value,
) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    let serde_json::Value::Object(parameters) = given else {
        panic!("parameters must be an object")
    };
    let report = sim
        .run_circleci_with(&event, parameters)
        .expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

fn run(sim: &mut Simulator, sha: &str, given: serde_json::Value) -> PipelineReport {
    run_on(sim, "main", sha, given)
}

fn suite(value: &str) -> serde_json::Value {
    serde_json::json!({ "suite": value })
}

fn none() -> serde_json::Value {
    serde_json::json!({})
}

// The value is read only where it can't name a script (`test`): handed to `src/run.sh`, it could
// (`sh "$1"`), so such a step always runs (#126's eleventh review).

/// Passes with the default, skips with it again, reruns (and fails) with `full`, and skips
/// again on the default's pass.
fn check(repo: &FixtureRepo) {
    repo.write("src/run.sh", RUN).generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(repo);

    let report = run(&mut sim, &sha, none());
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    let report = run(&mut sim, &sha, none());
    assert!(!report.ran("test"), "the same value skips: {report}");
    let report = run(&mut sim, &sha, suite("quick"));
    assert!(
        !report.ran("test"),
        "the default given as itself skips: {report}"
    );

    let report = run(&mut sim, &sha, suite("full"));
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

    let report = run(&mut sim, &sha, none());
    assert!(!report.ran("test"), "{report}");
}

fn job(repo: &FixtureRepo, definition: &str) {
    repo.write(".cigen/workflows/ci/jobs/test.yml", definition);
}

#[test]
fn a_job_that_names_a_pipeline_parameter_skips_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG);
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: test << pipeline.parameters.suite >> = full && exit 1; sh src/run.sh\n",
    );
    check(&repo);
}

#[test]
fn a_job_whose_command_names_a_pipeline_parameter_skips_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(
            ".cigen/commands/suite.yml",
            "description: Run the suite\nsteps:\n  - run: test << pipeline.parameters.suite >> = full && exit 1; sh src/run.sh\n",
        )
        .write(
            ".cigen/commands/tests.yml",
            "description: Run the tests\nsteps:\n  - suite\n",
        );
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - tests\n",
    );
    check(&repo);
}

#[test]
fn a_value_in_the_jobs_environment_skips_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG);
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nenv:\n  SUITE: << pipeline.parameters.suite >>\nsteps:\n  - run: test \"$SUITE\" = full && exit 1; sh src/run.sh\n",
    );
    check(&repo);
}

#[test]
fn a_value_in_a_when_condition_skips_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/run.sh", RUN);
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - when:\n      condition: << pipeline.parameters.flag >>\n      steps:\n        - run: sh src/run.sh full\n  - run: sh src/run.sh quick\n",
    );
    repo.generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    assert_eq!(
        run(&mut sim, &sha, none()).job("test").result,
        Outcome::Success
    );
    assert!(!run(&mut sim, &sha, none()).ran("test"));
    let report = run(&mut sim, &sha, serde_json::json!({ "flag": true }));
    assert!(report.ran("test"), "{report}");
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
}

#[test]
fn integers_and_text_with_quotes_and_newlines_skip_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/run.sh", "echo ok\n");
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo '<< pipeline.parameters.suite >> << pipeline.parameters.count >>'\n",
    );
    repo.generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let values = [
        suite("say \"hi\""),
        suite("two\nlines"),
        suite(""),
        serde_json::json!({ "count": 2 }),
    ];
    for given in &values {
        assert!(run(&mut sim, &sha, given.clone()).ran("test"), "{given}");
        assert!(!run(&mut sim, &sha, given.clone()).ran("test"), "{given}");
    }
}

/// `produce` writes the parameter to the workspace and `consume` checks it. `consume` doesn't
/// name the value, but its hash covers `produce`'s, which does.
#[test]
fn a_job_that_needs_a_pipeline_value_job_reruns_when_only_that_value_changes() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  parameters:\n    target:\n      type: string\n      default: good\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/produce.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: mkdir -p ~/ws && echo '<< pipeline.parameters.target >>' > ~/ws/target\n  - persist_to_workspace:\n      root: ~/ws\n      paths: [target]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/consume.yml",
        "image: cimg/base:current\nneeds: produce\ninputs: [\"src/**/*\"]\nsteps:\n  - attach_workspace:\n      at: ~/ws\n  - run: test \"$(cat ~/ws/target)\" = good\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let target = |value: &str| serde_json::json!({ "target": value });

    let report = run(&mut sim, &sha, none());
    assert_eq!(report.job("consume").result, Outcome::Success, "{report}");
    let report = run(&mut sim, &sha, none());
    assert!(!report.ran("produce") && !report.ran("consume"), "{report}");

    let report = run(&mut sim, &sha, target("bad"));
    assert!(
        report.ran("consume"),
        "consume's pass with `good` was reused: {report}"
    );
    assert_eq!(report.job("consume").result, Outcome::Failure, "{report}");
}

/// A job using the branch name that passed on `main` runs on a feature branch, which looks up
/// `main`'s passes too.
#[test]
fn a_job_using_the_branch_name_runs_on_another_branch() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: circleci\n");
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: test '<< pipeline.git.branch >>' = main\n",
    );
    repo.write("src/app.sh", "echo app\n").generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    assert_eq!(
        run(&mut sim, &sha, none()).job("test").result,
        Outcome::Success
    );
    assert!(!run(&mut sim, &sha, none()).ran("test"));
    let report = run_on(&mut sim, "feature", &sha, none());
    assert!(report.ran("test"), "main's pass was reused: {report}");
    assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
}

/// The hash steps read each value from a quoted heredoc ending in a line holding the pipeline's
/// id, which nobody can know when they trigger it: a value holding a delimiter line arrives
/// intact (it skips on its own pass) and runs nothing.
#[test]
fn a_value_holding_a_delimiter_line_hashes_intact_and_runs_nothing() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/run.sh", "echo ok\n");
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nenv:\n  SUITE: << pipeline.parameters.suite >>\nsteps:\n  - run: printf '%s' \"$SUITE\" > /dev/null\n",
    );
    repo.generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    for line in [
        "CIGEN_PARAMETER_VALUE_END",
        "CIGEN_PARAMETER_VALUE_END_",
        "CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>",
    ] {
        let value = suite(&format!(
            "harmless\n{line}\necho INJECTED >&2; touch PWNED\ncat <<'{line}'"
        ));
        for expect_run in [true, false] {
            let report = run(&mut sim, &sha, value.clone());
            assert_eq!(report.ran("test"), expect_run, "{line}: {report}");
            for job in ["setup", "test"] {
                if !report.ran(job) {
                    continue;
                }
                let injected = report
                    .job(job)
                    .steps
                    .iter()
                    .flat_map(|step| step.log.lines())
                    .any(|log| log.trim() == "INJECTED");
                assert!(!injected, "{job} ran the injected line: {report}");
            }
        }
    }
}
