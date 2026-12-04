//! A job that uses a pipeline value (`<< pipeline.parameters.suite >>`) skips on a pass with the
//! same value and reruns with another: the job's hash step and the setup job's plan both pass
//! the values it uses to `cigen hash --pipeline-value`, so each value has its own hash. A job
//! that needs it changes with it. A job the scanner can't vouch for (`pipeline.number`, an orb
//! step) always runs, and so does every job that needs it.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci\ncircleci:\n  parameters:\n    suite:\n      type: string\n      default: quick\n    flag:\n      type: boolean\n      default: false\n    count:\n      type: integer\n      default: 1\n";
/// Fails with `full`.
const RUN: &str =
    "if [ \"$1\" = full ]; then echo 'full suite fails'; exit 1; fi\necho \"$1 suite passes\"\n";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim
}

/// A push to `branch`, with these pipeline parameters.
fn run_on(sim: &mut Simulator, branch: &str, sha: &str, given: serde_json::Value) -> PipelineReport {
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
    assert!(!report.ran("test"), "the default given as itself skips: {report}");

    let report = run(&mut sim, &sha, suite("full"));
    assert!(report.ran("test"), "the quick suite's pass was reused: {report}");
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
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: sh src/run.sh << pipeline.parameters.suite >>\n",
    );
    check(&repo);
}

#[test]
fn a_job_whose_command_names_a_pipeline_parameter_skips_per_value() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write(
            ".cigen/commands/suite.yml",
            "description: Run the suite\nsteps:\n  - run: sh src/run.sh << pipeline.parameters.suite >>\n",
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
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nenv:\n  SUITE: << pipeline.parameters.suite >>\nsteps:\n  - run: sh src/run.sh \"$SUITE\"\n",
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
    repo.write(".cigen/config.yml", CONFIG).write("src/run.sh", "echo ok\n");
    job(
        &repo,
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: |\n      cat \\<<'END'\n      << pipeline.parameters.suite >> << pipeline.parameters.count >>\n      END\n",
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
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: mkdir -p \"${TMPDIR:-/tmp}/ws\" && echo '<< pipeline.parameters.target >>' > \"${TMPDIR:-/tmp}/ws/target\"\n  - persist_to_workspace:\n      root: /tmp/ws\n      paths: [target]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/consume.yml",
        "image: cimg/base:current\nneeds: produce\ninputs: [\"src/**/*\"]\nsteps:\n  - attach_workspace:\n      at: /tmp/ws\n  - run: test \"$(cat \"${TMPDIR:-/tmp}/ws/target\")\" = good\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let target = |value: &str| serde_json::json!({ "target": value });

    let report = run(&mut sim, &sha, none());
    assert_eq!(report.job("consume").result, Outcome::Success, "{report}");
    let report = run(&mut sim, &sha, none());
    assert!(
        !report.ran("produce") && !report.ran("consume"),
        "{report}"
    );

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

/// The jobs as written to `.circleci/main.yml`, as YAML text.
fn main_job(repo: &FixtureRepo, job: &str) -> String {
    let main: serde_yaml::Value = serde_yaml::from_str(
        &std::fs::read_to_string(repo.path().join(".circleci/main.yml")).unwrap(),
    )
    .unwrap();
    serde_yaml::to_string(&main["jobs"][job]).unwrap()
}

/// A value in an image or a service's image is planned, with the value in the hash step.
#[test]
fn a_job_whose_images_use_a_pipeline_value_hashes_it() {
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
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["image", "service"] {
        let definition = main_job(&repo, job);
        assert!(
            definition.contains("--uses-pipeline-value")
                && definition.contains("pipeline.parameters.tag"),
            "{job}: {definition}"
        );
    }
}

/// What the scanner can't vouch for keeps the job always running (no hash step), and every
/// job that needs it.
#[test]
fn per_pipeline_values_unreadable_tags_and_orb_steps_always_run() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/number.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo << pipeline.number >>\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/after.yml",
        "image: cimg/base:current\nneeds: orb\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo after\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/plain.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - run: echo plain\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    for job in ["number", "orb", "after"] {
        let definition = main_job(&repo, job);
        assert!(!definition.contains("cigen hash"), "{job}: {definition}");
    }
    assert!(main_job(&repo, "plain").contains("cigen hash"));
}

#[test]
fn a_pinned_orb_listed_as_reading_no_pipeline_values_is_planned() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@5.2.0\n  orbs_without_pipeline_values: [node]\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/orb.yml",
        "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
    )
    .write("src/app.sh", "echo app\n")
    .generate();
    assert!(main_job(&repo, "orb").contains("cigen hash"));
}

#[test]
fn moving_a_listed_orbs_pin_changes_the_jobs_hash() {
    let hash = |pin: &str| {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: circleci\ncircleci:\n  orbs:\n    node: circleci/node@{pin}\n  orbs_without_pipeline_values: [node]\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        )
        .write("src/app.sh", "echo app\n");
        repo.commit("initial");
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "orb"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    assert_ne!(hash("5.2.0"), hash("5.3.0"));
}

#[test]
fn a_listed_orb_must_be_pinned_to_an_exact_version() {
    for orbs in [
        "  orbs:\n    node: circleci/node@5\n",
        "  orbs:\n    node: circleci/node@volatile\n",
        "",
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!("provider: circleci\ncircleci:\n{orbs}  orbs_without_pipeline_values: [node]\n"),
        )
        .write(
            ".cigen/workflows/ci/jobs/orb.yml",
            "image: cimg/base:current\ninputs: [\"src/**/*\"]\nsteps:\n  - node/install\n",
        );
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .output()
            .unwrap();
        assert!(!output.status.success(), "{orbs}: {output:?}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("orbs_without_pipeline_values") && stderr.contains("node"),
            "{stderr}"
        );
    }
}
