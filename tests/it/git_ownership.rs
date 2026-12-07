//! A checkout owned by another user, as in a CI container job (`rust:latest` on GitHub
//! Actions), where git refuses with "detected dubious ownership in repository". cigen's git
//! commands trust the repository they run in, so `cigen hash` works there and matches the hash
//! computed anywhere else. `GIT_TEST_ASSUME_DIFFERENT_OWNER` is git's own switch for testing
//! this (git 2.47 in `rust:latest` honours it).

use crate::support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: rust:latest\n        inputs: ['**/*.md', 'Cargo.lock']\n        steps:\n          - run: make check\n";

fn hash(dir: &Path, other_owner: bool) -> std::process::Output {
    let mut command = support::cigen();
    command.args(["hash", "--job", "check"]).current_dir(dir);
    if other_owner {
        command.env("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1");
    }
    command.output().expect("run cigen hash")
}

fn assert_same_hash(project: &Path) {
    let own = hash(project, false);
    let other = hash(project, true);
    assert!(
        other.status.success(),
        "{}",
        String::from_utf8_lossy(&other.stderr)
    );
    assert!(own.status.success());
    assert_eq!(own.stdout, other.stdout);
}

#[test]
fn hashing_works_in_a_checkout_owned_by_another_user() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("README.md", "readme")
        .write("Cargo.lock", "lock");
    repo.commit("project");
    assert_same_hash(repo.path());
}

#[test]
fn hashing_works_when_the_project_is_a_subdirectory_of_that_checkout() {
    // git matches `safe.directory` against the repository's top level, not the directory it
    // runs in.
    let repo = FixtureRepo::new();
    repo.write("app/cigen.yml", CONFIG)
        .write("app/README.md", "readme")
        .write("app/Cargo.lock", "lock");
    repo.commit("project");
    assert_same_hash(&repo.path().join("app"));
}
