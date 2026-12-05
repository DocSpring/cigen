//! cigen's state in a job's checkout (`.cigen/cache/`, `.cigen/skip-cache/`) stays out of
//! `git status`: a job that fails on untracked files (`git ls-files --others --exclude-standard`)
//! passes with a skip flow, as it does without one. The hash step adds both directories to the
//! repository's `info/exclude`.

mod support;

use cigen_mockci::Outcome;
use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

#[test]
fn cigen_state_isnt_an_untracked_file() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      \
         test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
         steps:\n          - run: { name: Run tests, command: sh src/test.sh }\n          \
         - run:\n              name: Check for untracked files\n              \
         command: test -z \"$(git ls-files --others --exclude-standard)\"\n",
    )
    .write("src/test.sh", "echo testing\n")
    .generate();
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    assert!(job.ran(TEST_STEP), "{run}");
}
