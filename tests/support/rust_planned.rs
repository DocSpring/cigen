//! Fixtures for a floating Rust channel resolved by the plan and checked before recording
//! (`tests/floating_rust_planned.rs`, `tests/floating_rust_toolchain_check.rs`): `file://` dist
//! servers, and the fake `rustup` (`super::FAKE_RUSTUP`), which installs from
//! `$FAKE_RUSTUP_DIST` when a test sets it.

use super::FakeRustup;
use super::fixture_repo::FixtureRepo;
use cigen_mockci::{Outcome, PipelineReport, RunReport, Simulator};
use std::path::Path;

pub const SHA_A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub const SHA_B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
pub const TESTS: &str = "Run tests";
pub const UNCHECKED: &str = "cigen check-toolchains::Rust `stable`";

/// A dist server whose `stable` checksum is `sha`. A test may write its path into a step, so it
/// lives under a neutral root (`/tmp` where there is one), not the checkout's own temporary
/// directory, whose name may hold a word cigen reads as a command (#941).
pub fn dist(sha: &str) -> tempfile::TempDir {
    let neutral = Path::new("/tmp");
    let builder = tempfile::Builder::new()
        .prefix("rust-dist")
        .tempdir_in(neutral);
    let dir = builder.unwrap_or_else(|_| tempfile::tempdir().unwrap());
    publish(dir.path(), sha);
    dir
}

pub fn publish(dist: &Path, sha: &str) {
    std::fs::create_dir_all(dist.join("dist")).unwrap();
    std::fs::write(
        dist.join("dist/channel-rust-stable.toml.sha256"),
        format!("{sha}  channel-rust-stable.toml\n"),
    )
    .unwrap();
}

pub fn url(dist: &Path) -> String {
    format!("file://{}", dist.display())
}

/// A rust job; `extra` is more of its config (indented as a job's keys), `workflow` the
/// workflow's own keys.
pub fn project(provider: &str, workflow: &str, extra: &str) -> FixtureRepo {
    project_with(provider, workflow, extra, "")
}

/// As `project`, with `steps` (indented as a job's steps) after the tests.
pub fn project_with(provider: &str, workflow: &str, extra: &str, steps: &str) -> FixtureRepo {
    project_with_files(provider, workflow, extra, steps, &[])
}

/// As `project_with`, with `files` (path, contents) written before it generates.
pub fn project_with_files(
    provider: &str,
    workflow: &str,
    extra: &str,
    steps: &str,
    files: &[(&str, &str)],
) -> FixtureRepo {
    let image = if provider == "circleci" {
        "cimg/base:current"
    } else {
        "ubuntu-latest"
    };
    let repo = FixtureRepo::new();
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: {provider}\nworkflows:\n  ci:\n{workflow}    jobs:\n      test:\n        \
             image: {image}\n        inputs: ['src/**']\n        modules: [rust]\n{extra}        \
             steps:\n          - run: {{ name: {TESTS}, command: cargo test }}\n{steps}"
        ),
    )
    .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
    .write("rust-toolchain.toml", "[toolchain]\nchannel = \"stable\"\n")
    .write("src/lib.rs", "pub fn one() {}\n")
    .generate();
    repo
}

/// The simulator, resolving `stable` from `hashed` and installing it from `installed`.
pub fn simulator(repo: &FixtureRepo, hashed: &Path, installed: &Path) -> Simulator {
    let mut sim = super::skip::simulator(repo);
    sim.runner_env("CIGEN_RUST_DIST_URL", &url(hashed))
        .runner_env("FAKE_RUSTUP_DIST", &url(installed))
        .stub_action("Swatinem/rust-cache", [])
        .fake_rustup()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap();
    sim
}

/// The job's logs, joined.
pub fn log(run: &RunReport) -> String {
    run.job("test")
        .steps
        .iter()
        .map(|step| step.log.as_str())
        .collect()
}

/// Whether the test job did its work in a planned run (the plan skips it otherwise), with
/// the run green and the job's hash the plan's.
pub fn planned_ran(run: &RunReport) -> bool {
    super::planner::green(run);
    let job = run.job("test");
    match job.result {
        Outcome::Success => {
            assert!(job.ran(TESTS), "{run}");
            true
        }
        Outcome::Skipped => {
            assert!(job.steps.is_empty(), "{run}");
            false
        }
        other => panic!("test ended {other:?}\n{run}"),
    }
}

pub const PLANNER: &str = "    skip: planner\n";

/// Whether the test job ran in a CircleCI pipeline (the plan leaves it out otherwise).
pub fn circleci_ran(report: &PipelineReport) -> bool {
    assert_eq!(
        report.job("cigen_gate").result,
        Outcome::Success,
        "{report}"
    );
    report.ran("test")
}

pub fn circleci_log(report: &PipelineReport) -> String {
    super::circleci::log(report, "test")
}

/// A step that deletes the file the hash step wrote for `cigen check-toolchains`, wherever it
/// is, as a `git clean -xdf` or a step that empties a temporary directory would.
pub const DELETES_THE_TOOLCHAINS_FILE: &str = "          - run:\n              name: Clean up\n              \
     command: T=$RUNNER_TEMP/cigen-toolchains.json; rm -f .cigen/toolchains.json \"$T\"\n";
