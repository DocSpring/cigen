//! The kache module's write keys under names of their own, end to end in mockci: the repository's
//! secrets hold only the read-only keys and the `kache-write` environment's hold only the write
//! keys. A push to `save_branch` gets the write keys; a pull request and another branch name no
//! environment and get the read-only keys.

mod support;

use support::FakeRustup;

use cigen_mockci::{Event, Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, simulator};

const SETUP: &str = "Set up kache";

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci.yml",
            "github:\n  on:\n    push: {}\n    pull_request: {}\n",
        )
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - rust\n  - kache:\n      save_branch: main\n      remote:\n        bucket: build-cache\n        \
             access_key_secret: KACHE_RO_ACCESS_KEY_ID\n        secret_key_secret: KACHE_RO_SECRET_ACCESS_KEY\n        \
             write_access_key_secret: KACHE_RW_ACCESS_KEY_ID\n        \
             write_secret_key_secret: KACHE_RW_SECRET_ACCESS_KEY\ninputs: \"src/**\"\nsteps:\n  - run:\n      \
             name: Run tests\n      command: cargo test\n",
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

fn run(repo: &FixtureRepo, event: &Event) -> RunReport {
    let mut sim = simulator(repo);
    sim.stub_action("Swatinem/rust-cache", [])
        .stub_action("kunobi-ninja/kache-action", [])
        .fake_rustup()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim.secret("KACHE_RO_ACCESS_KEY_ID", "read-id")
        .secret("KACHE_RO_SECRET_ACCESS_KEY", "read-secret")
        .environment_secret("kache-write", "KACHE_RW_ACCESS_KEY_ID", "write-id")
        .environment_secret("kache-write", "KACHE_RW_SECRET_ACCESS_KEY", "write-secret");
    sim.run(WORKFLOW, event).unwrap()
}

/// (environment, access key, secret key) the kache action was given.
fn credentials(run: &RunReport) -> (Option<String>, String, String) {
    assert!(run.triggered, "{run}");
    let job = run.job("test");
    assert_eq!(job.result, Outcome::Success, "{run}");
    let input = |name: &str| {
        let prefix = format!("with.{name}: ");
        job.step(SETUP)
            .log
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .unwrap_or_else(|| panic!("no `{name}` input\n{run}"))
            .to_string()
    };
    (
        job.environment.clone(),
        input("s3-access-key-id"),
        input("s3-secret-access-key"),
    )
}

#[test]
fn only_a_push_to_the_save_branch_gets_the_write_environments_keys() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let read = (None, "read-id".to_string(), "read-secret".to_string());
    let push = |branch: &str| Event::Push {
        branch: branch.into(),
        sha: sha.clone(),
    };
    assert_eq!(
        credentials(&run(&repo, &push("main"))),
        (
            Some("kache-write".to_string()),
            "write-id".to_string(),
            "write-secret".to_string()
        )
    );
    assert_eq!(credentials(&run(&repo, &push("feature"))), read);
    let pull_request = Event::PullRequest {
        number: 3,
        head: "feature".into(),
        base: "main".into(),
        sha: sha.clone(),
    };
    assert_eq!(credentials(&run(&repo, &pull_request)), read);
}
