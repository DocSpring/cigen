//! A scheduled run never skips (#46). It's how a project notices that something outside its
//! inputs broke the build (a new nightly, a yanked dependency, a changed service image), so
//! the jobs run even when an earlier run passed with the same hash.

use crate::support;

use cigen_mockci::Event;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
    .write(
        ".cigen/workflows/ci/config.yml",
        "github:\n  on:\n    push: { branches: [main] }\n    schedule:\n      - cron: '0 3 * * *'\n",
    )
    .write(
        ".cigen/workflows/ci/jobs/test.yml",
        "image: rust:latest\ninputs: ['src/**/*']\nsteps:\n  - run:\n      name: Run tests\n      command: sh src/test.sh\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    repo
}

fn schedule(sha: &str) -> Event {
    Event::OnBranch {
        name: "schedule".into(),
        branch: "main".into(),
        sha: sha.into(),
    }
}

#[test]
fn a_scheduled_run_runs_jobs_that_already_passed() {
    let repo = fixture();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()));
    assert!(
        !tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()),
        "a push of the same commit skips"
    );
    assert!(
        tests_ran(&sim.run(WORKFLOW, &schedule(&sha)).unwrap()),
        "a scheduled run must run the job"
    );
    assert!(
        !tests_ran(&sim.run(WORKFLOW, &push(&sha)).unwrap()),
        "pushes still skip afterwards"
    );

    // A scheduled run that misses records its pass for the pushes after it.
    repo.write("src/test.sh", "echo testing again\n");
    let changed = repo.commit("change the test");
    assert!(tests_ran(&sim.run(WORKFLOW, &schedule(&changed)).unwrap()));
    assert!(
        !tests_ran(&sim.run(WORKFLOW, &push(&changed)).unwrap()),
        "a push skips on the scheduled run's pass"
    );
}
