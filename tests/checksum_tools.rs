//! #637, end to end: `rhash -c`, `sha3sum -c`, `b3sum -c` and a signature check that names only
//! the signature read files cigen doesn't hash. Editing one must never leave the job skipping:
//! either cigen refuses the step, or the job runs again.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job runs `check`, then its tests, with only `src/**` as inputs.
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
    .write("vendor/tool.tar.gz", "one\n")
    .write("vendor/checksums.sha3", "0000  vendor/tool.tar.gz\n")
    .write("vendor/tool.tar.gz.asc", "signature\n");
    repo
}

/// Each check reads `vendor/tool.tar.gz` without naming it on its command line.
const CHECKS: [&str; 10] = [
    "rhash -c vendor/checksums.sha3 || true",
    "rhash --check vendor/checksums.sha3 || true",
    "rhash --check-embedded vendor/tool.tar.gz.asc || true",
    "sha3sum -c vendor/checksums.sha3 || true",
    "sha3sum -a 256 --check vendor/checksums.sha3 || true",
    "b3sum -c vendor/checksums.sha3 || true",
    "gpg --verify vendor/tool.tar.gz.asc || true",
    "gpg --batch --verify vendor/tool.tar.gz.asc || true",
    "gpgv vendor/tool.tar.gz.asc || true",
    "gpg vendor/tool.tar.gz.asc || true",
];

#[test]
fn a_file_a_check_reads_unnamed_runs_the_job_again_or_is_refused() {
    for check in CHECKS {
        let repo = repo_with(check);
        if let Err(error) = repo.try_generate() {
            assert!(error.contains(support::REFUSED), "{check}\n{error}");
            continue;
        }
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(first.job("test").ran(TEST_STEP), "{check}\n{first}");

        repo.write("vendor/tool.tar.gz", "two\n");
        let sha = repo.commit("change the checked file");
        let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(
            second.job("test").ran(TEST_STEP),
            "{check}: the file the check reads changed, so the job must run\n{second}"
        );
    }
}

#[test]
fn a_signature_check_that_names_its_data_file_still_reads() {
    // cigen hashes both files, so the step needs no refusal.
    for check in [
        "gpg --verify vendor/tool.tar.gz.asc vendor/tool.tar.gz",
        "gpgv --keyring vendor/key.gpg vendor/tool.tar.gz.asc vendor/tool.tar.gz",
        "gpg --batch --import vendor/key.asc",
    ] {
        assert_eq!(repo_with(check).try_generate(), Ok(()), "{check}");
    }
}
