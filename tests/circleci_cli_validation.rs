//! `cigen generate` checks CircleCI's configs with the `circleci` CLI when one is on `PATH`. Only
//! the CLI's verdict that a config is invalid fails the generate. A `circleci` that can't
//! validate (inside a CircleCI job it's the agent's helper, which exits without reading its
//! input) gives a warning naming it, and the configs are written.

mod support;

use std::os::unix::fs::PermissionsExt;
use support::fixture_repo::FixtureRepo;

/// A project, and a `bin` directory holding a fake `circleci` that runs `script` for
/// `config validate` and answers `version`.
fn project(script: &str) -> (FixtureRepo, std::path::PathBuf) {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        "provider: circleci\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: cimg/base:current\n        \
         inputs: ['src/**']\n        steps:\n          - run: echo tested\n",
    )
    .write("src/app.txt", "one\n");
    let bin = repo.path().join(".git/fake-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let cli = bin.join("circleci");
    std::fs::write(
        &cli,
        format!("#!/bin/sh\nif [ \"$1\" = version ]; then echo 0.1.0; exit 0; fi\n{script}\n"),
    )
    .unwrap();
    std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
    (repo, bin)
}

fn generate(repo: &FixtureRepo, bin: &std::path::Path) -> (bool, String) {
    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let output = support::cigen()
        .arg("generate")
        .current_dir(repo.path())
        .env("PATH", path)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

/// The agent's helper inside a job: it answers `version`, and exits at once on `config validate`
/// without reading the config, so writing it hits a broken pipe.
#[test]
fn a_cli_that_exits_without_reading_the_config_only_warns() {
    let (repo, bin) = project("echo 'not a command of this helper' >&2; exit 1");
    let (ok, text) = generate(&repo, &bin);
    assert!(ok, "{text}");
    assert!(text.contains("CIRCLECI_CLI_COULDNT_VALIDATE"), "{text}");
    assert!(
        text.contains(&format!(
            "couldn't validate with {}",
            bin.join("circleci").display()
        )),
        "{text}"
    );
    assert!(repo.path().join(".circleci/config.yml").is_file(), "{text}");
    assert!(repo.path().join(".circleci/main.yml").is_file(), "{text}");
}

/// One that reads the config but can't reach CircleCI (no network, no token) only warns too.
#[test]
fn a_cli_that_reads_the_config_but_fails_otherwise_only_warns() {
    let (repo, bin) =
        project("cat > /dev/null; echo 'Error: dial tcp: no route to host' >&2; exit 255");
    let (ok, text) = generate(&repo, &bin);
    assert!(ok, "{text}");
    assert!(text.contains("no route to host"), "{text}");
}

/// The CLI's verdict that a config is invalid still fails the generate, with what it said.
#[test]
fn a_real_verdict_that_the_config_is_invalid_fails() {
    let (repo, bin) = project(
        "cat > /dev/null; echo 'Error: ERROR IN CONFIG FILE:' >&2; echo '[#/jobs/test] extraneous key [bogus] is not permitted' >&2; exit 255",
    );
    let (ok, text) = generate(&repo, &bin);
    assert!(!ok, "{text}");
    assert!(text.contains("extraneous key [bogus]"), "{text}");
}

/// A CLI that validates the config is silent.
#[test]
fn a_cli_that_validates_gives_no_warning() {
    let (repo, bin) = project("cat > /dev/null; echo 'Config input is valid.'");
    let (ok, text) = generate(&repo, &bin);
    assert!(ok, "{text}");
    assert!(!text.contains("CIRCLECI_CLI_COULDNT_VALIDATE"), "{text}");
}
