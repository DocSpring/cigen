//! The `services` module end to end in mockci: the job finds its services through the variables
//! the module sets, on the runner and in a container, and reruns when anything about a service
//! changes. mockci starts no containers; it gives steps the `job` context GitHub would.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator, tests_ran};

/// A project whose `test` job uses the module with `services`, in `image` (empty: the runner).
fn services_fixture(services: &str, image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    write_job(&repo, services, image);
    repo.write("src/index.js", "export const one = 1;\n")
        .generate();
    repo
}

fn write_job(repo: &FixtureRepo, services: &str, image: &str) {
    let image = if image.is_empty() {
        String::new()
    } else {
        format!("image: {image}\n")
    };
    repo.write(
        ".cigen/workflows/ci/jobs/test.yml",
        &format!(
            "{image}modules:\n  - services: {services}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo \"url=$DATABASE_URL redis=$REDIS_URL pg=$PGHOST:$PGPORT\"\n"
        ),
    );
}

#[test]
fn the_job_connects_on_the_runner_and_in_a_container() {
    // On the runner: 127.0.0.1 at the host port Docker picked (mockci starts at 32768).
    let repo = services_fixture("{ postgres: '17', redis: '7.4' }", "");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "url=postgres://postgres:postgres@127.0.0.1:32768/postgres redis=redis://127.0.0.1:32769 pg=127.0.0.1:32768"
        ),
        "{run}"
    );

    // In a container: the service's name, at its own port.
    let repo = services_fixture("{ postgres: '17', redis: '7.4' }", "node:22");
    let mut sim = simulator(&repo);
    let run = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    assert!(tests_ran(&run));
    let log = &run.job("test").step(TEST_STEP).log;
    assert!(
        log.contains(
            "url=postgres://postgres:postgres@postgres:5432/postgres redis=redis://redis:6379 pg=postgres:5432"
        ),
        "{run}"
    );
}

#[test]
fn changing_a_service_reruns_the_job() {
    let base = "{ postgres: '17' }";
    for changed in [
        "{ postgres: '16' }",
        "{ postgres: { image: 'postgres:17@sha256:1111111111111111111111111111111111111111111111111111111111111111' } }",
        "{ postgres: { version: '17', name: db } }",
        "{ postgres: { version: '17', env: { POSTGRES_DB: app } } }",
        "{ postgres: { version: '17', env: { POSTGRES_INITDB_ARGS: --data-checksums } } }",
        "{ postgres: '17', redis: '7.4' }",
    ] {
        let repo = services_fixture(base, "");
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
        assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

        write_job(&repo, changed, "");
        repo.generate();
        let sha = repo.commit("change the service");
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            tests_ran(&run),
            "changing to {changed} should rerun the job\n{run}"
        );
    }
}
