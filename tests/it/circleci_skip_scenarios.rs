//! End-to-end tests of job skipping on CircleCI: generate the setup and main configs with
//! cigen, run the pipeline in mockci's CircleCI mode, change the repository, and run it again.
//! The setup job looks up each job's pass and continues without the jobs that already passed;
//! `cigen_gate` stands for them all.

use crate::support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const BUILD: &str = "image: cimg/base:current\ninputs: \"@app\"\nsteps:\n  - run:\n      name: Build\n      command: sh src/build.sh\n";
const TEST: &str = "image: cimg/base:current\nneeds: build\ninputs:\n  - \"@app\"\n  - \"tests/**/*\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh tests/test.sh\n";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: circleci\ninput_groups:\n  app:\n    - \"src/**/*\"\n",
    )
    .write(".cigen/workflows/ci/jobs/build.yml", BUILD)
    .write(".cigen/workflows/ci/jobs/test.yml", TEST)
    .write("src/build.sh", "echo building\n")
    .write("tests/test.sh", "echo testing\n")
    .write("README.md", "# fixture\n")
    .generate();
    repo
}

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn push(sha: &str) -> Event {
    Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    }
}

/// Runs the pipeline, checks the setup job and the gate passed, and returns it.
fn run_green(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let report = sim.run_circleci(&push(sha)).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report
}

#[test]
fn an_unchanged_tree_skips_and_a_changed_input_runs() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");

    let report = run_green(&mut sim, &first);
    assert!(report.ran("build") && report.ran("test"), "{report}");

    let report = run_green(&mut sim, &first);
    assert!(!report.ran("build") && !report.ran("test"), "{report}");

    repo.write("src/build.sh", "echo building more\n");
    let changed = repo.commit("change an input of both jobs");
    let report = run_green(&mut sim, &changed);
    assert!(report.ran("build") && report.ran("test"), "{report}");

    let report = run_green(&mut sim, &changed);
    assert!(!report.ran("build") && !report.ran("test"), "{report}");
}

#[test]
fn a_job_that_runs_keeps_the_passed_job_it_needs() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    run_green(&mut sim, &repo.commit("initial"));

    repo.write("tests/test.sh", "echo testing more\n");
    let changed = repo.commit("change only the tests");
    let report = run_green(&mut sim, &changed);
    assert!(report.ran("test"), "{report}");
    assert!(
        report.ran("build"),
        "test needs build, so build runs: {report}"
    );
}

#[test]
fn a_failure_fails_the_gate_and_records_no_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    repo.write("tests/test.sh", "echo failing; exit 1\n");
    let broken = repo.commit("break the tests");

    for _ in 0..2 {
        let report = sim.run_circleci(&push(&broken)).expect("run the pipeline");
        assert_eq!(report.job("test").result, Outcome::Failure, "{report}");
        assert_eq!(
            report.job("cigen_gate").result,
            Outcome::Failure,
            "{report}"
        );
        assert!(
            report
                .job("cigen_gate")
                .steps
                .iter()
                .any(|step| step.log.contains("didn't pass: test")),
            "{report}"
        );
        assert!(
            report.ran("build"),
            "test runs again and needs build: {report}"
        );
    }
}

#[test]
fn the_gate_passes_when_every_job_was_skipped() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    run_green(&mut sim, &first);

    let report = run_green(&mut sim, &first);
    let gate = report.job("cigen_gate");
    assert!(
        gate.steps
            .iter()
            .all(|step| step.name != "Attaching Workspace"),
        "a gate with nothing to check has no workspace to attach: {report}"
    );
}

#[test]
fn a_fork_build_records_no_pass() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    // mockci doesn't model fork builds; CircleCI sets these only for a pull request from a fork.
    sim.runner_env("CIRCLE_PR_USERNAME", "someone-else");
    sim.runner_env("CIRCLE_PR_REPONAME", "fork");
    let first = repo.commit("initial");

    for _ in 0..2 {
        let report = run_green(&mut sim, &first);
        assert!(report.ran("build") && report.ran("test"), "{report}");
        let test = report.job("test");
        assert!(
            test.step("Mark pass")
                .log
                .contains("A fork build records no pass"),
            "{report}"
        );
        assert!(
            test.steps.iter().all(|step| step.name != "Record pass"),
            "{report}"
        );
    }
}

#[test]
fn skip_cache_runs_every_job() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    run_green(&mut sim, &first);

    let mut parameters = serde_json::Map::new();
    parameters.insert("skip_cache".into(), serde_json::Value::Bool(true));
    let report = sim
        .run_circleci_with(&push(&first), parameters)
        .expect("run the pipeline");
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    assert!(report.ran("build") && report.ran("test"), "{report}");
}
