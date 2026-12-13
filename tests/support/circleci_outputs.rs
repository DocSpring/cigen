//! The producer and consumer CircleCI's outputs tests share: `build` copies `src/version` into
//! `dist/app.txt` (its `artifacts:`), and `test`, which needs it, prints what it got.

use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Event, Outcome, PipelineReport, Simulator};

pub const OUTPUTS: &str = "cigen-outputs-v1-build-";

pub fn fixture(build_command: &str) -> FixtureRepo {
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

pub const BUILDS: &str = "mkdir -p dist && cp src/version dist/app.txt";

pub fn simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = Simulator::new(repo.path()).expect("start mockci");
    sim.runner_env("CIGEN_RELEASE_URL", &super::release::release_url());
    sim.runner_env("CIGEN_IMAGE_DIGESTS", &super::image_digests_url());
    sim
}

pub fn run(sim: &mut Simulator, sha: &str) -> PipelineReport {
    run_on(sim, "main", sha)
}

/// A push of `sha` to `branch`, whose setup job must succeed.
pub fn run_on(sim: &mut Simulator, branch: &str, sha: &str) -> PipelineReport {
    let event = Event::Push {
        branch: branch.into(),
        sha: sha.into(),
    };
    let report = sim.run_circleci(&event).expect("run the pipeline");
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
}

pub fn got(report: &PipelineReport) -> String {
    let log = &report.job("test").step("Run tests").log;
    log.lines()
        .find_map(|line| line.strip_prefix("got: "))
        .unwrap_or_else(|| panic!("the test printed no output: {report}"))
        .to_string()
}

/// Whether `job` has a step named `name` in the report.
pub fn has_step(report: &PipelineReport, job: &str, name: &str) -> bool {
    report.job(job).steps.iter().any(|step| step.name == name)
}
