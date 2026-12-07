//! A moving image tag end to end, in mockci, against a fake registry: the job's hash covers the
//! digest the tag points to, so when the tag moves to a new image the job runs, and a registry
//! cigen can't reach runs it every time.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::registry::{FakeRegistry, digest};
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture(image: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: {image}\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: echo tested\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

/// A simulator whose runner asks the fake registry, not the test's stand-in digests.
fn registry_simulator(repo: &FixtureRepo) -> cigen_mockci::Simulator {
    let mut sim = simulator(repo);
    sim.runner_env("CIGEN_IMAGE_DIGESTS", "");
    sim
}

#[test]
fn a_tag_that_moves_to_a_new_image_reruns_the_job() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = fixture(&format!("{}/app:latest", registry.host));
    let mut sim = registry_simulator(&repo);
    let sha = repo.commit("initial");

    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(registry.heads() >= 2, "the hash step asked the registry");

    // Same commit, same config: only the image behind the tag changed.
    registry.set_digest(&digest('b'));
    let moved = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        tests_ran(&moved),
        "a new image behind the tag must rerun the job\n{moved}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    // Back to the first image, whose pass is recorded.
    registry.set_digest(&digest('a'));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
}

#[test]
fn a_registry_cigen_cant_reach_runs_the_job_every_time() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = fixture(&format!("{}/app:latest", registry.host));
    let mut sim = registry_simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    registry.stop();
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&run), "{run}");
        let log = run.to_string();
        assert!(log.contains("couldn't be resolved"), "{log}");
        assert!(log.contains("pin it by digest"), "{log}");
    }
}

#[test]
fn a_digest_pinned_image_never_asks_the_registry() {
    let registry = FakeRegistry::start(&digest('a'));
    let repo = fixture(&format!("{}/app:latest@{}", registry.host, digest('c')));
    let mut sim = registry_simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    registry.set_digest(&digest('b'));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert_eq!(registry.heads(), 0);
}
