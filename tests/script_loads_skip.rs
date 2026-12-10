//! #631 end to end in mockci: a job whose script sources a helper skips once it has passed, and
//! runs again when the helper changes, though the helper is in no `inputs` list.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: rust:latest\ninputs: scripts/ci/test.sh\nsteps:\n  - run:\n      name: Run tests\n      command: sh scripts/ci/test.sh\n",
        )
        .write(
            "scripts/ci/test.sh",
            ". \"$(dirname \"$0\")/../shared/helpers.sh\"\necho \"testing with $HELPERS\"\n",
        )
        .write("scripts/shared/helpers.sh", "HELPERS=1\n")
        .write("README.md", "# fixture\n")
        .generate();
    repo
}

#[test]
fn a_job_skips_then_runs_when_a_helper_its_script_sources_changes() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));

    repo.write("README.md", "# fixture, edited\n");
    let readme = repo.commit("a file nothing loads");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&readme)).unwrap()));

    repo.write("scripts/shared/helpers.sh", "HELPERS=2\n");
    let helper = repo.commit("the sourced helper");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&helper)).unwrap()));
}
