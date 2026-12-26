//! #956: on GitHub Actions, a private container's login written as a secret
//! (`${{ secrets.REG_PASSWORD }}`) reaches `cigen hash` through its hash step's `env`, and the
//! planner's, so the job skips once its image's digest is known. The secret appears nowhere else
//! in the workflow, and a job whose secret isn't set still runs.

mod support;

use support::fixture_repo::FixtureRepo;
use support::registry::{FakeRegistry, digest};
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const PASSWORD: &str = "correct-horse-battery";
const SECRET: &str = "${{ secrets.REG_PASSWORD }}";

/// A GitHub project whose `test` job runs in a private image of `registry`, in a workflow
/// with a planner when `planner` is set.
fn fixture(registry: &FakeRegistry, planner: bool) -> FixtureRepo {
    let skip = if planner { "    skip: planner\n" } else { "" };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        image:\n          \
             name: '{}/app:1'\n          credentials: {{ username: bot, password: '{SECRET}' }}\n        \
             inputs: \"src/**\"\n        steps:\n          - run:\n              name: Run tests\n              \
             command: echo tested\n",
            registry.host
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// Whether `test` did its work in a run of the workflow, with or without its planner.
fn ran(sim: &mut cigen_mockci::Simulator, sha: &str, planner: bool) -> bool {
    if !planner {
        return tests_ran(&sim.run(WORKFLOW, &push(sha)).unwrap());
    }
    let run = support::planner::run(sim, &push(sha));
    support::planner::green(&run);
    let job = run.job("test");
    if job.result == cigen_mockci::Outcome::Skipped {
        assert!(
            job.steps.is_empty(),
            "a job the plan skips gets no runner\n{run}"
        );
        return false;
    }
    assert_eq!(job.result, cigen_mockci::Outcome::Success, "{run}");
    job.ran("Run tests")
}

/// A simulator that asks the stub registry, with the repository secret set when `secret` is.
fn sim(repo: &FixtureRepo, secret: bool) -> cigen_mockci::Simulator {
    let mut sim = simulator(repo);
    sim.runner_env("CIGEN_IMAGE_DIGESTS", "");
    if secret {
        sim.secret("REG_PASSWORD", PASSWORD);
    }
    sim
}

fn workflow(repo: &FixtureRepo) -> String {
    std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap()
}

#[test]
fn a_secret_login_reaches_the_hash_step_and_the_job_skips() {
    for planner in [false, true] {
        let skip = if planner { "planner" } else { "in_job" };
        let registry = FakeRegistry::start(&digest('a'));
        registry.require_login("bot", PASSWORD);
        let repo = fixture(&registry, planner);
        let text = workflow(&repo);
        let name = cigen::hashing::floating::login_variable(SECRET).unwrap();
        assert!(
            text.contains(&format!("{name}: {SECRET}")),
            "{skip}:\n{text}"
        );
        // The container's own login, the job's hash step, and under the planner its hash step.
        let expected = if planner { 3 } else { 2 };
        assert_eq!(
            text.matches("secrets.REG_PASSWORD").count(),
            expected,
            "{skip}:\n{text}"
        );

        let mut sim = sim(&repo, true);
        let sha = repo.commit("initial");
        assert!(ran(&mut sim, &sha, planner), "{skip}");
        assert!(!ran(&mut sim, &sha, planner), "{skip}: the digest is known");
        registry.set_digest(&digest('b'));
        assert!(ran(&mut sim, &sha, planner), "{skip}: the tag moved");
    }
}

#[test]
fn without_the_secret_the_job_runs_every_time() {
    let registry = FakeRegistry::start(&digest('a'));
    registry.require_login("bot", PASSWORD);
    let repo = fixture(&registry, false);
    let mut sim = sim(&repo, false);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}
