//! `- modules:` steps end to end, in mockci on GitHub Actions and CircleCI: a job's own step runs
//! before the module it places (installing a native library before `bundle install`); cigen's
//! skip check still runs before every job and module step; a skipped job runs nothing from
//! either side of the marker; and moving the marker reruns the job.

use crate::support;

use cigen_mockci::{JobReport, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;
use support::ruby::*;
use support::skip::{WORKFLOW, push, simulator};

const NATIVE: &str = "Install native libraries";
const TESTS: &str = "Run tests";

/// The job's file: `image`, the ruby module, and `steps` (YAML list items).
fn job(image: &str, steps: &str) -> String {
    format!(
        "image: {image}\nmodules:\n  - ruby: {{ cache: false }}\ninputs: \"lib/**\"\nsteps:\n{steps}"
    )
}

const NATIVE_FIRST: &str = "  - run: { name: Install native libraries, command: echo native }\n  \
                            - modules: [ruby]\n  - run: { name: Run tests, command: bundle exec rake }\n";
const MODULES_FIRST: &str = "  - modules: [ruby]\n  \
                             - run: { name: Install native libraries, command: echo native }\n  \
                             - run: { name: Run tests, command: bundle exec rake }\n";

fn project(provider: &str, image: &str) -> FixtureRepo {
    let repo = files(provider, image, "");
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job(image, NATIVE_FIRST),
    )
    .generate();
    repo
}

/// The index of the step named `name`, which must have run.
fn ran_at(job: &JobReport, name: &str) -> usize {
    let index = job
        .steps
        .iter()
        .position(|step| step.name == name)
        .unwrap_or_else(|| panic!("no step `{name}`\n{job}"));
    assert_ne!(job.steps[index].outcome, Outcome::Skipped, "{name}\n{job}");
    index
}

/// Whether any step named `name` ran.
fn any_ran(job: &JobReport, name: &str) -> bool {
    job.steps
        .iter()
        .any(|step| step.name == name && step.outcome != Outcome::Skipped)
}

/// The first step that checks the job's pass: cigen's hash step, before anything of the job's.
fn skip_check_at(job: &JobReport) -> usize {
    job.steps
        .iter()
        .position(|step| step.name.to_lowercase().contains("hash"))
        .unwrap_or_else(|| panic!("no hash step\n{job}"))
}

fn assert_runs_in_order(job: &JobReport, first: &str, second: &str) {
    let check = skip_check_at(job);
    let (a, b) = (ran_at(job, first), ran_at(job, second));
    assert!(check < a.min(b), "the skip check runs first\n{job}");
    assert!(a < b, "`{first}` runs before `{second}`\n{job}");
    assert!(b < ran_at(job, TESTS), "{job}");
}

fn assert_ran_nothing(job: &JobReport) {
    for name in [NATIVE, INSTALL, TESTS] {
        assert!(!any_ran(job, name), "a skipped job runs no `{name}`\n{job}");
    }
}

#[test]
fn github_runs_a_job_step_before_the_module_it_places() {
    let repo = project("github", "ubuntu-latest");
    let mut sim = github_simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_runs_in_order(first.job("test"), NATIVE, INSTALL);

    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(second.job("test").result, Outcome::Success, "{second}");
    assert_ran_nothing(second.job("test"));

    // Moving the marker changes what the job runs, so it reruns.
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job("ubuntu-latest", MODULES_FIRST),
    )
    .generate();
    let moved = repo.commit("modules first");
    let third = sim.run(WORKFLOW, &push(&moved)).unwrap();
    assert_runs_in_order(third.job("test"), INSTALL, NATIVE);
}

fn circleci_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    fakes(&mut sim, "3.4.1");
    sim
}

#[test]
fn circleci_runs_a_job_step_before_the_module_it_places() {
    let image = "cimg/ruby:3.4.1";
    let repo = project("circleci", image);
    let mut sim = circleci_simulator(&repo);
    let sha = repo.commit("initial");
    let first = circleci_run(&mut sim, &sha);
    assert!(first.ran("test"), "{first}");
    assert_runs_in_order(first.job("test"), NATIVE, INSTALL);

    // The planner leaves a passed job out of the pipeline, so nothing of it runs at all.
    let second = circleci_run(&mut sim, &sha);
    assert!(!second.ran("test"), "an unchanged job skips\n{second}");
    assert!(
        !second
            .workflows
            .values()
            .any(|run| run.jobs.contains_key("test")),
        "{second}"
    );

    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &job(image, MODULES_FIRST),
    )
    .generate();
    let moved = repo.commit("modules first");
    let third = circleci_run(&mut sim, &moved);
    assert!(
        third.ran("test"),
        "moving the marker reruns the job\n{third}"
    );
    assert_runs_in_order(third.job("test"), INSTALL, NATIVE);
}
