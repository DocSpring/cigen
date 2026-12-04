//! A floating Rust toolchain (`stable`, `nightly`, `1.80`) is resolved when hashing, so a new
//! release changes the job's hash and the job runs (#46). The dist server is a `file://`
//! directory here (`CIGEN_RUST_DIST_URL`).

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

fn config(toolchain: &str) -> String {
    format!(
        "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        modules:
          - rust: {toolchain}
        steps:
          - run: cargo test
"
    )
}

fn project(toolchain: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(toolchain))
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("src/lib.rs", "v1");
    repo.commit("c1");
    repo
}

/// A dist server whose `channel` checksum is `sha`.
fn publish(dist: &Path, channel: &str, sha: &str) {
    std::fs::create_dir_all(dist.join("dist")).unwrap();
    std::fs::write(
        dist.join(format!("dist/channel-rust-{channel}.toml.sha256")),
        format!("{sha}  channel-rust-{channel}.toml\n"),
    )
    .unwrap();
}

fn hash(repo: &Path, dist: &Path) -> (String, String) {
    let output = support::cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo)
        .env("CIGEN_RUST_DIST_URL", format!("file://{}", dist.display()))
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    (
        String::from_utf8_lossy(&output.stdout).trim().to_string(),
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

#[test]
fn a_new_release_of_the_channel_changes_the_hash() {
    let repo = project("{ toolchain: stable }");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), "stable", SHA_A);
    let (first, _) = hash(repo.path(), dist.path());
    assert_eq!(
        hash(repo.path(), dist.path()).0,
        first,
        "same release, same hash"
    );
    publish(dist.path(), "stable", SHA_B);
    assert_ne!(
        hash(repo.path(), dist.path()).0,
        first,
        "a new stable must rerun the job"
    );
}

#[test]
fn the_default_toolchain_is_stable_and_floats() {
    let repo = project("{}");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), "stable", SHA_A);
    let (first, _) = hash(repo.path(), dist.path());
    publish(dist.path(), "stable", SHA_B);
    assert_ne!(hash(repo.path(), dist.path()).0, first);
}

#[test]
fn a_failed_fetch_gives_a_hash_used_once() {
    let repo = project("{ toolchain: nightly }");
    let missing = tempfile::tempdir().unwrap();
    let (first, warning) = hash(repo.path(), missing.path());
    assert!(warning.contains("couldn't be resolved"), "{warning}");
    assert_ne!(
        hash(repo.path(), missing.path()).0,
        first,
        "no pass may match"
    );
}

#[test]
fn an_exact_version_isnt_fetched() {
    let repo = project("{ toolchain: 1.80.1 }");
    let missing = tempfile::tempdir().unwrap();
    let (first, warning) = hash(repo.path(), missing.path());
    assert!(warning.is_empty(), "{warning}");
    assert_eq!(hash(repo.path(), missing.path()).0, first);
}

#[test]
fn a_toolchain_files_channel_floats_too() {
    let repo = project("{}");
    repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.80\"\n");
    repo.commit("c2: a toolchain file");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), "1.80", SHA_A);
    let (first, _) = hash(repo.path(), dist.path());
    publish(dist.path(), "1.80", SHA_B);
    assert_ne!(
        hash(repo.path(), dist.path()).0,
        first,
        "1.80 moved to a new 1.80.x"
    );

    repo.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.80.1\"\n");
    repo.commit("c3: pinned");
    let missing = tempfile::tempdir().unwrap();
    let (_, warning) = hash(repo.path(), missing.path());
    assert!(
        warning.is_empty(),
        "an exact file pin isn't fetched: {warning}"
    );
}

#[test]
fn explain_resolves_as_hash_does() {
    let repo = project("{ toolchain: stable }");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), "stable", SHA_A);
    let (hashed, _) = hash(repo.path(), dist.path());
    let output = support::cigen()
        .args(["explain", "test", "--format", "json"])
        .current_dir(repo.path())
        .env(
            "CIGEN_RUST_DIST_URL",
            format!("file://{}", dist.path().display()),
        )
        .output()
        .expect("run cigen explain");
    let explained: serde_json::Value = serde_json::from_slice(&output.stdout).expect("JSON");
    assert_eq!(explained["hash"], hashed.as_str());
    let also = explained["also_hashed"].to_string();
    assert!(
        also.contains("`stable` channel's current manifest"),
        "{also}"
    );
}

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// c1 on 1 January, then README-only commits on 2 and 4 January. A new stable comes out on
/// 3 January.
fn history() -> (FixtureRepo, tempfile::TempDir) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("{ toolchain: stable }"))
        .write("Cargo.toml", "[package]\nname = \"demo\"\n")
        .write("src/lib.rs", "v1")
        .write("README.md", "v1");
    repo.commit_at("c1", START);
    repo.write("README.md", "v2");
    repo.commit_at("c2", START + DAY);
    repo.write("README.md", "v3");
    repo.commit_at("c3: after a stable release", START + 3 * DAY);

    let dist = tempfile::tempdir().unwrap();
    std::fs::write(
        dist.path().join("manifests.txt"),
        "static.rust-lang.org/dist/2025-12-11/channel-rust-stable.toml
static.rust-lang.org/dist/2026-01-03/channel-rust-stable.toml
static.rust-lang.org/dist/2026-01-03/channel-rust-nightly.toml
",
    )
    .unwrap();
    (repo, dist)
}

fn dist_env(dist: &Path) -> String {
    format!("file://{}", dist.display())
}

#[test]
fn replay_reruns_a_job_after_a_release_of_its_channel() {
    let (repo, dist) = history();
    let env = dist_env(dist.path());
    let report = support::replay::report(
        repo.path(),
        &["--last", "3"],
        &[("CIGEN_RUST_DIST_URL", env.as_str())],
    );
    assert_eq!(support::replay::counts(&report, "test"), (2, 1));
    assert_eq!(report["model"]["floating_channels"][0], "rust stable");
    assert!(support::replay::notes(&report).contains("reruns after each release"));

    let fixed = support::replay::report(
        repo.path(),
        &["--last", "3", "--no-resolve"],
        &[("CIGEN_RUST_DIST_URL", env.as_str())],
    );
    assert_eq!(support::replay::counts(&fixed, "test"), (1, 2));
    assert!(support::replay::notes(&fixed).contains("never changing"));
}

#[test]
fn replay_without_the_release_list_fails_with_the_fix() {
    let (repo, _dist) = history();
    let missing = tempfile::tempdir().unwrap();
    let env = dist_env(missing.path());
    let output = support::replay::run(
        repo.path(),
        &["--last", "3"],
        &[("CIGEN_RUST_DIST_URL", env.as_str())],
    );
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--no-resolve"), "{stderr}");
}

/// End to end in mockci: the job passes and then skips, until a new stable is published.
#[test]
fn a_generated_job_reruns_after_a_stable_release() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run:\n      name: Run tests\n      command: cargo test\n",
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let sha = repo.commit("initial");
    let dist = tempfile::tempdir().unwrap();
    publish(dist.path(), "stable", SHA_A);

    let mut sim = support::skip::simulator(&repo);
    sim.runner_env("CIGEN_RUST_DIST_URL", &dist_env(dist.path()))
        .stub_action("Swatinem/rust-cache", [])
        .provide_command("rustup", "echo \"rustup $*\"\n")
        .unwrap()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    let run = |sim: &mut cigen_mockci::Simulator| {
        let report = sim
            .run(support::skip::WORKFLOW, &support::skip::push(&sha))
            .unwrap();
        support::skip::tests_ran(&report)
    };
    assert!(run(&mut sim));
    assert!(!run(&mut sim), "same stable, same hash: skip");
    publish(dist.path(), "stable", SHA_B);
    assert!(run(&mut sim), "a new stable must rerun the job");
}
