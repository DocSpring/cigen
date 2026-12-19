//! #544: a step that runs `pre-commit` or `lefthook` reads their config, and the project scripts
//! its hooks run, when it runs: editing any of them moves the job's hash.

mod support;

use support::working_directory::{job_hash, step};

fn config(command: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n{}",
        step(command)
    )
}

const PRE_COMMIT: &str = "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        \
                          entry: ./scripts/lint.sh\n        language: script\n";
const LEFTHOOK: &str =
    "pre-commit:\n  commands:\n    check:\n      run: sh scripts/check.sh {staged_files}\n";

/// Asserts that editing `edited` moves the hash of a job whose step runs `command`, with the
/// files `files` beside it.
fn editing_moves_the_hash(command: &str, files: &[(&str, &str)], edited: &str) {
    let config = config(command);
    let hash = |text: &str| {
        let mut all: Vec<(&str, &str)> = vec![
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
        ];
        all.extend(files.iter().filter(|(path, _)| *path != edited).copied());
        all.push((edited, text));
        job_hash(&all)
    };
    let one = hash("one\n");
    // A step cigen refuses has a hash used once: the same files must give the same hash.
    assert_eq!(one, hash("one\n"), "{command}: the hash must be stable");
    assert_ne!(
        one,
        hash("two\n"),
        "{command}: editing {edited} must move the hash"
    );
}

#[test]
fn a_pre_commit_config_and_its_local_hooks_are_inputs() {
    let files = [
        (".pre-commit-config.yaml", PRE_COMMIT),
        ("scripts/lint.sh", "echo lint\n"),
    ];
    for command in [
        "pre-commit run --all-files",
        "uv run pre-commit run -a",
        "python -m pre_commit run --all-files",
        "prek run --all-files",
    ] {
        editing_moves_the_hash(command, &files, ".pre-commit-config.yaml");
        editing_moves_the_hash(command, &files, "scripts/lint.sh");
    }
    editing_moves_the_hash(
        "pre-commit run --all-files",
        &[
            (".pre-commit-config.yml", PRE_COMMIT),
            ("scripts/lint.sh", "echo lint\n"),
        ],
        ".pre-commit-config.yml",
    );
    editing_moves_the_hash(
        "pre-commit run -c ci/hooks.yaml --all-files",
        &[
            ("ci/hooks.yaml", PRE_COMMIT),
            ("scripts/lint.sh", "echo lint\n"),
        ],
        "ci/hooks.yaml",
    );
}

#[test]
fn a_lefthook_config_its_scripts_and_its_runs_are_inputs() {
    let files = [
        ("lefthook.yml", LEFTHOOK),
        ("scripts/check.sh", "echo check\n"),
        (".lefthook/pre-commit/extra.sh", "echo extra\n"),
        ("lefthook-local.yml", "pre-commit:\n  parallel: true\n"),
    ];
    for command in [
        "lefthook run pre-commit",
        "lefthook run pre-commit --all-files",
    ] {
        for edited in [
            "lefthook.yml",
            "scripts/check.sh",
            ".lefthook/pre-commit/extra.sh",
            "lefthook-local.yml",
        ] {
            editing_moves_the_hash(command, &files, edited);
        }
    }
}

/// The control: a job that runs no hook runner doesn't hash its config.
#[test]
fn a_job_that_runs_no_hook_runner_doesnt_hash_its_config() {
    let config = config("echo hi");
    let hash = |text: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            (".pre-commit-config.yaml", text),
        ])
    };
    assert_eq!(hash("repos: []\n"), hash("repos: [] # edited\n"));
}
