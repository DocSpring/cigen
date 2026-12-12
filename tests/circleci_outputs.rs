//! A producer's `artifacts:` on CircleCI, run in mockci: the producer packs its outputs and hands
//! them to the jobs that need it through the workspace, and saves them in a cache entry of their
//! own just before its pass marker, only when it records (DIRECTION.md, "Restoring a skipped
//! producer's outputs"). Restoring them where the plan skipped the producer is the next step.

mod support;

use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};
use support::fixture_repo::FixtureRepo;

const OUTPUTS: &str = "cigen-outputs-v1-build-";

fn fixture(build_command: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    let build = format!(
        "image: cimg/base:current\ninputs: \"src/**/*\"\nartifacts: [{{path: dist}}]\nsteps:\n  - run:\n      name: Build\n      command: {build_command}\n"
    );
    repo.write(".cigen/config.yml", "provider: circleci\n")
        .write(".cigen/workflows/ci/jobs/build.yml", &build)
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: cimg/base:current\nneeds: build\ninputs: \"tests/**/*\"\nsteps:\n  - run:\n      name: Run tests\n      command: sh tests/test.sh\n",
        )
        .write("src/version", "one\n")
        .write("tests/test.sh", "echo \"got: $(cat dist/app.txt)\"\n")
        .write(".gitignore", "dist/\n")
        .generate();
    repo
}

const BUILDS: &str = "mkdir -p dist && cp src/version dist/app.txt";

fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &support::image_digests_url());
    sim
}

fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: "main".into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

fn got(report: &PipelineReport) -> String {
    let log = &report.job("test").step("Run tests").log;
    log.lines()
        .find_map(|line| line.strip_prefix("got: "))
        .unwrap_or_else(|| panic!("the test printed no output: {report}"))
        .to_string()
}

#[test]
fn a_changed_producer_hands_its_new_outputs_on() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &repo.commit("initial"));
    assert_eq!(first.job("cigen_gate").result, Outcome::Success, "{first}");
    assert_eq!(got(&first), "one", "{first}");

    repo.write("src/version", "two\n");
    let second = run(&mut sim, &repo.commit("change the version"));
    assert!(second.ran("build") && second.ran("test"), "{second}");
    assert_eq!(got(&second), "two", "{second}");
}

#[test]
fn outputs_are_saved_before_the_marker() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let names: Vec<&str> = report
        .job("build")
        .steps
        .iter()
        .map(|step| step.name.as_str())
        .collect();
    let at = |name: &str| {
        names
            .iter()
            .position(|step| *step == name)
            .unwrap_or_else(|| panic!("build has no `{name}` step: {report}"))
    };
    assert!(at("Build") < at("Pack the job's outputs"), "{report}");
    assert!(at("Mark pass") < at("Save the job's outputs"), "{report}");
    assert!(at("Save the job's outputs") < at("Record pass"), "{report}");
    assert!(sim.cached_copy(OUTPUTS, 0).is_ok(), "{report}");
}

#[test]
fn a_missing_output_fails_the_producer_and_saves_nothing() {
    let repo = fixture("echo built nothing");
    let mut sim = simulator(&repo);
    let report = run(&mut sim, &repo.commit("initial"));
    let build = report.job("build");
    assert_eq!(build.result, Outcome::Failure, "{report}");
    assert!(
        build
            .step("Pack the job's outputs")
            .log
            .contains("build lists dist in artifacts:"),
        "{report}"
    );
    assert!(!report.ran("test"), "{report}");
    assert!(sim.cached_copy(OUTPUTS, 0).is_err(), "{report}");
    assert!(
        sim.cached_copy("cigen-pass-v2-build-", 0).is_err(),
        "{report}"
    );
}

#[test]
fn a_fork_build_hands_its_outputs_on_and_saves_none() {
    let repo = fixture(BUILDS);
    let mut sim = simulator(&repo);
    // mockci doesn't model fork builds; CircleCI sets these only for a pull request from a fork.
    sim.runner_env("CIRCLE_PR_USERNAME", "someone-else");
    sim.runner_env("CIRCLE_PR_REPONAME", "fork");
    let report = run(&mut sim, &repo.commit("initial"));
    assert_eq!(got(&report), "one", "{report}");
    assert!(
        report
            .job("build")
            .steps
            .iter()
            .all(|step| step.name != "Save the job's outputs"),
        "{report}"
    );
    assert!(sim.cached_copy(OUTPUTS, 0).is_err(), "{report}");
}
