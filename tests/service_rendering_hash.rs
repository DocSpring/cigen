//! A top-level service's `entrypoint` and `command`, which CircleCI renders since #494 and GitHub
//! since #531, are in the hash of every job that names the service: changing one reruns the job.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: circleci
services:
  db:
    image: postgres:16
    entrypoint: [docker-entrypoint.sh]
    command: [postgres, -c, fsync=off]
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        services: [db]
        inputs: ["src/**"]
        steps:
          - run: make test
"#;

/// `cigen hash --job test` with `config`.
fn hash(config: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_services_command_and_entrypoint_are_in_the_jobs_hash() {
    let base = hash(CONFIG);
    assert_ne!(
        base,
        hash(&CONFIG.replace("fsync=off", "fsync=on")),
        "command"
    );
    assert_ne!(
        base,
        hash(&CONFIG.replace("[docker-entrypoint.sh]", "[sh]")),
        "entrypoint"
    );
    let without = CONFIG.replace("    command: [postgres, -c, fsync=off]\n", "");
    assert_ne!(base, hash(&without), "a command removed");
}

/// The same on GitHub, which takes both as strings.
#[test]
fn a_github_services_command_and_entrypoint_are_in_the_jobs_hash() {
    let github = CONFIG
        .replace("provider: circleci", "provider: github")
        .replace("[docker-entrypoint.sh]", "docker-entrypoint.sh")
        .replace("[postgres, -c, fsync=off]", "postgres -c fsync=off");
    let base = hash(&github);
    assert_ne!(
        base,
        hash(&github.replace("fsync=off", "fsync=on")),
        "command"
    );
    assert_ne!(
        base,
        hash(&github.replace("entrypoint: docker-entrypoint.sh", "entrypoint: sh")),
        "entrypoint"
    );
}
