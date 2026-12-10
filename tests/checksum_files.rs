//! #620, end to end: `sha256sum -c` reads the files its checklist names, and cigen doesn't hash
//! them, so the step is refused. Trusted, with those files in the job's inputs, the job runs again
//! when one changes.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job checks `vendor/SHA256SUMS` with `check`, then runs its tests.
/// `trusted` adds `trust_inputs` to the check, with `vendor/**` in the job's inputs, as the
/// error's help says.
fn repo_with(check: &str, trusted: bool) -> FixtureRepo {
    let (inputs, trust) = match trusted {
        true => (
            "['src/**', 'vendor/**']",
            ", trust_inputs: the checklist and its files are inputs",
        ),
        false => ("['src/**']", ""),
    };
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: {inputs}\n        \
             steps:\n          - {{ run: {{ name: Check, command: '{check}' }}{trust} }}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("vendor/tool.bin", "one\n")
    .write("vendor/SHA256SUMS", "0000  vendor/tool.bin\n");
    repo
}

const CHECKS: [&str; 3] = [
    "sha256sum -c vendor/SHA256SUMS || true",
    "sha256sum -c < vendor/SHA256SUMS || true",
    "{ sha256sum -c || true; } < vendor/SHA256SUMS",
];

#[test]
fn a_checksum_check_of_a_checklist_is_refused() {
    // Under `strict_inputs` the job can't skip on files cigen doesn't hash: it's an error.
    for check in CHECKS {
        let error = repo_with(check, false).try_generate().unwrap_err();
        assert!(error.contains(support::REFUSED), "{check}\n{error}");
        assert!(
            error.contains("a checksum check of a checklist's files"),
            "{check}\n{error}"
        );
    }
}

#[test]
fn a_file_a_checklist_names_runs_the_job_again_when_it_changes() {
    for check in CHECKS {
        let repo = repo_with(check, true);
        repo.generate();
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
