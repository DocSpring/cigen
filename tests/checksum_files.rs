//! #620, end to end: `sha256sum -c` reads the files its checklist names, and cigen doesn't hash
//! them. When one changes and nothing the job declares does, the job runs again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job checks `vendor/SHA256SUMS` with `check`, then runs its tests.
fn repo_with(check: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Check, command: '{check}' }}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("vendor/tool.bin", "one\n")
    .write("vendor/SHA256SUMS", "0000  vendor/tool.bin\n")
    .generate();
    repo
}

#[test]
fn a_file_a_checklist_names_runs_the_job_again_when_it_changes() {
    for check in [
        "sha256sum -c vendor/SHA256SUMS || true",
        "sha256sum -c < vendor/SHA256SUMS || true",
        "{ sha256sum -c || true; } < vendor/SHA256SUMS",
    ] {
        let repo = repo_with(check);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{check}\n{first}");

        repo.write("vendor/tool.bin", "two\n");
        let sha = repo.commit("change the checked file");
        let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            second.job("test").ran(TEST_STEP),
            "{check}: the file the checklist names changed, so the job must run\n{second}"
        );
    }
}
