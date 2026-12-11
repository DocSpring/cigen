//! #564, end to end: a step that downloads a file outside the project leaves what cigen can't
//! hash. When what's downloaded changes and nothing in the commit does, the job runs again; a
//! literal write outside the project skips the second time. Under `strict_inputs` the download is
//! an error; set aside with `strict_inputs: false`, the job still runs every time (#626).

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job runs `setup` and then reads `~/.npmrc`, generated, with `job`
/// lines in the job.
fn repo_with(setup: &str, job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n{job}        \
             steps:\n          - run: {{ name: Set up, command: '{setup}' }}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "cat ~/.npmrc 2>/dev/null || true\n")
    .generate();
    repo
}

#[test]
fn a_download_outside_the_project_runs_again_when_what_it_fetches_changes() {
    let served = tempfile::tempdir().unwrap();
    let npmrc = served.path().join("npmrc");
    std::fs::write(&npmrc, "registry=https://one.example/\n").unwrap();
    let repo = repo_with(
        &format!("curl -sSLo ~/.npmrc file://{}", npmrc.display()),
        "        strict_inputs: false\n",
    );
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{first}");

    std::fs::write(&npmrc, "registry=https://two.example/\n").unwrap();
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        second.job("test").ran(TEST_STEP),
        "the download changed, so the job must run again\n{second}"
    );
}

#[test]
fn a_literal_write_outside_the_project_skips_the_second_time() {
    let repo = repo_with("mkdir -p ~/.config/tool && touch ~/.config/tool/ready", "");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{first}");
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(!second.job("test").ran(TEST_STEP), "{second}");
}
