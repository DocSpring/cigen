//! cigen's skip actions (#628) end to end in mockci, on what a job's hash covers: a changed input
//! reruns a job that passed, and a stated runner whose value is an array (`toJSON` writes it over
//! several lines) reaches `cigen hash` whole, from the job's own `runs-on` or another job's.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A workflow whose `big` job runs on the runner `vars.RUNNER` names, and whose `test` job runs
/// on `ubuntu-latest`, or on that runner too when `test_runner` says so.
fn fixture(test_runner: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      big:\n        image: ubuntu-latest\n        \
             inputs: ['big/**']\n        runner_platform: linux\n        github:\n          \
             runs-on: '${{{{ fromJSON(vars.RUNNER) }}}}'\n        steps:\n          \
             - run: {{ name: Big, command: echo big }}\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n{test_runner}        steps:\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("big/data.txt", "large\n")
    .generate();
    repo
}

const OWN_RUNNER: &str = "        runner_platform: linux\n        github:\n          \
                          runs-on: '${{ fromJSON(vars.RUNNER) }}'\n";

#[test]
fn a_changed_input_reruns_a_passing_job_through_the_actions() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "[\"ubuntu-latest\"]");
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    repo.write("src/test.sh", "echo testing again\n");
    let sha = repo.commit("change the test");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert_eq!(run.job("test").result, Outcome::Success, "{run}");
    repo.write("src/extra.sh", "echo extra\n");
    let sha = repo.commit("add a file");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

/// The stated runner is set in the `skip-start` step's `env:`, as the inline hash step set it,
/// so the hash covers the same value it did, every line of it: a runner array that differs only
/// on its second line reruns the job.
#[test]
fn an_array_runner_reaches_the_hash_whole() {
    let repo = fixture(OWN_RUNNER);
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["test"]["steps"].as_sequence().unwrap();
    let start = (steps.iter())
        .find(|step| step["id"].as_str() == Some("cigen"))
        .expect("the job uses skip-start");
    assert_eq!(
        start["env"]["CIGEN_RUNS_ON_0"].as_str(),
        Some("${{ toJSON(fromJSON(vars.RUNNER)) }}"),
        "{text}"
    );
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "[\"ubuntu-latest\"]");
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(run.job("test").result, Outcome::Success, "{run}");
    assert!(tests_ran(&run), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    sim.var("RUNNER", "[\"ubuntu-latest\", \"large-disk\"]");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(tests_ran(&run), "{run}");
}

/// Every hash step passes every stated job's runner, so another job's array runner reaches this
/// job's hash too, and must neither fail it nor stop it skipping.
#[test]
fn another_jobs_array_runner_leaves_a_job_to_skip() {
    let repo = fixture("");
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "[\"ubuntu-latest\"]");
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(run.job("test").result, Outcome::Success, "{run}");
    assert_eq!(run.job("big").result, Outcome::Success, "{run}");
    assert!(tests_ran(&run), "{run}");
    let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(again.job("test").result, Outcome::Success, "{again}");
    assert!(!tests_ran(&again), "{again}");
}
