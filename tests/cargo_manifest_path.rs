//! #1088: cargo reads the manifest `--manifest-path` names as TOML and never runs it, so the
//! files its text mentions (a CHANGELOG, then a guide with a shell snippet) aren't searched as
//! scripts the step runs. The manifest is still an input: editing it reruns the job. A step that
//! runs the same file some other way is still refused.

mod support;

use cigen_mockci::Simulator;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

const MANIFEST: &str = "[package]\nname = \"a\"\nversion = \"0.1.0\"\nedition = \"2021\"\nexclude = [\"CHANGELOG.md\"]\n";

/// A crate whose manifest mentions `CHANGELOG.md`, which links to `docs/guide.md`, which shows
/// `source "$SETUP"`: followed as scripts, that's a file sourced by a path cigen can't see.
fn repo(first: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['crates/**']\n        steps:\n          \
             - run: {first:?}\n          - run: {{ name: Run tests, command: sh crates/a/check.sh }}\n"
        ),
    )
    .write("crates/a/Cargo.toml", MANIFEST)
    .write("crates/a/src/lib.rs", "pub fn f() {}\n")
    .write("crates/a/check.sh", "echo checked\n")
    .write("crates/a/CHANGELOG.md", "See the [guide](../../docs/guide.md).\n")
    .write("docs/guide.md", "To set up, run:\n\n    source \"$SETUP\"\n");
    repo.commit("a crate");
    repo
}

fn validate(first: &str) -> std::process::Output {
    support::cigen()
        .current_dir(repo(first).path())
        .args(["validate"])
        .output()
        .unwrap()
}

#[test]
fn a_manifest_given_to_cargo_is_read_not_run() {
    for first in [
        "cargo test --manifest-path crates/a/Cargo.toml",
        "cargo test --manifest-path=crates/a/Cargo.toml",
        "cargo +stable clippy --manifest-path crates/a/Cargo.toml --all-targets",
        "cargo metadata --format-version 1 --manifest-path ./crates/a/Cargo.toml > /dev/null",
        "cross build --target aarch64-linux-android --manifest-path crates/a/Cargo.toml",
    ] {
        let output = validate(first);
        assert!(output.status.success(), "{first}: {output:?}");
    }
}

#[test]
fn a_step_that_runs_the_manifest_otherwise_is_still_refused() {
    for first in [
        "cargo test --manifest-path crates/a/Cargo.toml && sh crates/a/Cargo.toml",
        "sh crates/a/Cargo.toml",
        // Only the option's value is read: a manifest named as another argument is followed.
        "cargo run --bin x -- crates/a/Cargo.toml",
    ] {
        let output = validate(first);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains("which sources a file by a path"),
            "{first}: {stderr}"
        );
    }
}

fn cargo_simulator(repo: &FixtureRepo) -> Simulator {
    let mut sim = simulator(repo);
    sim.provide_command("cargo", "echo \"cargo $*\"\n").unwrap();
    sim
}

#[test]
fn editing_the_manifest_still_reruns_the_job() {
    let repo = repo("cargo test --manifest-path crates/a/Cargo.toml");
    repo.generate();
    let mut sim = cargo_simulator(&repo);
    let first = repo.commit("generate");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    let again = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(!tests_ran(&again), "the job must skip\n{again}");

    repo.write("crates/a/Cargo.toml", &MANIFEST.replace("0.1.0", "0.2.0"));
    let changed = repo.commit("bump the crate");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(
        tests_ran(&run),
        "editing the manifest must rerun the job\n{run}"
    );
}
