//! Service containers in mockci's GitHub mode: it starts none, but it gives each job the `job`
//! context GitHub would, so steps can find a service: `job.container.id` is set only in a
//! container job, and `job.services.<id>.ports` maps each container port to its host port.

mod support;

use cigen_mockci::{Event, Outcome, Simulator};
use support::fixture_repo::FixtureRepo;

const SHOW: &str = "echo \"container=${{ job.container.id }} mapped=${{ job.services.db.ports['5432'] }} fixed=${{ job.services.cache.ports['6379'] }} host=${{ job.container.id && 'db' || 'localhost' }}\"";

#[test]
fn the_job_context_names_the_container_and_each_services_ports() {
    let workflow = format!(
        r#"on: push
jobs:
  runner:
    runs-on: ubuntu-latest
    services:
      db:
        image: postgres:16
        ports: ['5432']
      cache:
        image: redis:7
        ports: ['6379:6379']
    steps:
      - run: {SHOW}
  container:
    runs-on: ubuntu-latest
    container: node:22
    services:
      db:
        image: postgres:16
        ports: ['5432/tcp']
      cache:
        image: redis:7
    steps:
      - run: {SHOW}
"#
    );
    let repo = FixtureRepo::new();
    repo.write(".github/workflows/ci.yml", &workflow);
    let sha = repo.commit("initial");
    let mut sim = Simulator::new(repo.path()).unwrap();
    let event = Event::Push {
        branch: "main".into(),
        sha,
    };
    let run = sim.run(".github/workflows/ci.yml", &event).unwrap();

    let runner = run.job("runner");
    assert_eq!(runner.result, Outcome::Success, "{run}");
    // A port with no host port gets a free one, as Docker picks; a fixed one keeps its own.
    assert!(
        runner.steps[0]
            .log
            .contains("container= mapped=32768 fixed=6379 host=localhost"),
        "{run}"
    );

    let container = run.job("container");
    assert_eq!(container.result, Outcome::Success, "{run}");
    assert!(
        container.steps[0]
            .log
            .contains("container=mockci-container mapped=32768 fixed= host=db"),
        "{run}"
    );
}

#[test]
fn a_service_needs_an_image_and_ports_must_be_ports() {
    for (services, error) in [
        ("db: { ports: ['5432'] }", "service `db` needs an `image`"),
        (
            "db: { image: postgres:16, ports: ['postgres'] }",
            "`postgres` isn't a port",
        ),
        (
            "db: { image: postgres:16, network: host }",
            "service `db`: unknown service key `network`",
        ),
        // GitHub takes a service's `command` as one string (#541).
        (
            "db: { image: postgres:16, command: [run] }",
            "service `db`: `command` must be one string",
        ),
    ] {
        let workflow = format!(
            "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    services:\n      {services}\n    steps:\n      - run: echo\n"
        );
        let repo = FixtureRepo::new();
        repo.write(".github/workflows/ci.yml", &workflow);
        let path = repo.path().join(".github/workflows/ci.yml");
        let message = format!("{:#}", cigen_mockci::workflow::load(&path).unwrap_err());
        assert!(message.contains(error), "{services}: {message}");
    }
}
