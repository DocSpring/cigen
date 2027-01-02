//! Shared helpers for integration tests that run the `cigen` binary.
//!
//! `cigen generate` spawns provider plugins as separate binaries. `cargo test` only builds the
//! binaries of the package under test, so a clean checkout has no provider binaries yet. These
//! helpers build them once per test process and point the CLI at them.

#![allow(dead_code)]

pub mod apt;
pub mod artifacts;
pub mod background;
#[cfg(unix)]
pub mod breaking;
pub mod case_folding;
pub mod circleci;
pub mod circleci_outputs;
pub mod compose_routes;
pub mod container_mounts;
pub mod deno;
pub mod doc_examples;
pub mod fixture_repo;
pub mod go;
pub mod image_digests;
pub mod java;
pub mod node_floating;
pub mod partial_clone;
pub mod pass_store;
pub mod plan_indexes;
pub mod plan_reasons;
pub mod planner;
pub mod planner_steps;
pub mod playwright;
pub mod python;
pub mod queue;
pub mod registry;
pub mod release;
pub mod replay;
pub mod replay_history;
pub mod ruby;
pub mod rust_planned;
pub mod s3_store;
pub mod skip;
pub mod skip_actions;
pub mod submodule;
pub mod templates;
pub mod validate;
pub mod working_directory;

use assert_cmd::Command;

/// What `generate` and `validate` say about a step cigen refuses under `strict_inputs`.
pub const REFUSED: &str = "cigen can't read all of it";

/// What they say about a step refused for what it leaves for later steps (#595).
pub const LEAVES_REFUSED: &str = "cigen can't follow what it leaves for later steps";

/// Whether `text` says a step is refused, either way.
#[allow(dead_code)]
pub fn says_refused(text: &str) -> bool {
    text.contains(REFUSED) || text.contains(LEAVES_REFUSED)
}
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const PROVIDER_PACKAGES: &[&str] = &["cigen-provider-github", "cigen-provider-circleci"];

pub fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The directory holding the provider binaries and `cigen-starlark`, built on first use.
pub fn plugin_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(build_providers)
}

/// Puts `FAKE_RUSTUP` on the runner, with a `RUSTUP_HOME` of the simulator's own. mockci gives
/// each step the host's `RUSTUP_HOME`, so the fake would write into the host's real
/// `update-hashes`, which tests running at once would share.
pub trait FakeRustup {
    fn fake_rustup(&mut self) -> &mut Self;
}

impl FakeRustup for cigen_mockci::Simulator {
    fn fake_rustup(&mut self) -> &mut Self {
        let home = self
            .scratch_dir("rustup")
            .expect("make the fake rustup's home");
        self.provide_command("rustup", FAKE_RUSTUP)
            .expect("provide the fake rustup")
            .runner_env("RUSTUP_HOME", &home.to_string_lossy())
    }
}

/// A fake `rustup` for mockci jobs that keeps what the real one keeps for `cigen
/// check-toolchains`: for each channel on the dist server it installs from, the first 20 hex
/// digits of the manifest's checksum, in `$RUSTUP_HOME/update-hashes/<channel>-<host>`. It
/// installs from `$FAKE_RUSTUP_DIST`, else from the dist `cigen hash` resolves channels from
/// (`$CIGEN_RUST_DIST_URL`), so a test can give it an older manifest than the hash saw.
pub const FAKE_RUSTUP: &str = r#"dist="${FAKE_RUSTUP_DIST:-${CIGEN_RUST_DIST_URL:-}}"
dist="${dist#file://}"
home="${RUSTUP_HOME:-$HOME/.rustup}"
mkdir -p "$home/update-hashes"
for file in "$dist"/dist/channel-rust-*.toml.sha256; do
  [ -f "$file" ] || continue
  channel="${file##*/channel-rust-}"
  channel="${channel%.toml.sha256}"
  head -c 20 "$file" > "$home/update-hashes/$channel-x86_64-unknown-linux-gnu"
done
case "$*" in
  "show active-toolchain") echo "stable-x86_64-unknown-linux-gnu (default)" ;;
  show) echo "Default host: x86_64-unknown-linux-gnu" ;;
  *) echo "rustup $*" ;;
esac
"#;

/// The local stand-in for the Rust dist server (`tests/fixtures/rust-dist`), so a floating
/// toolchain resolves without the network and the same way every run.
pub fn rust_dist_url() -> String {
    format!(
        "file://{}",
        repo_root().join("tests/fixtures/rust-dist").display()
    )
}

/// The stand-in for every container registry, as a `file://` URL: one fixed digest for every
/// image, so a test's images never move unless it writes its own digests.
pub fn image_digests_url() -> String {
    format!(
        "file://{}",
        repo_root()
            .join("tests/fixtures/image-digests.json")
            .display()
    )
}

/// The stand-in for running command inputs, as a `file://` URL: one fixed output for every
/// command, so a fixture's commands (`gh`, `date`) never run in a test.
pub fn command_outputs_url() -> String {
    format!(
        "file://{}",
        repo_root()
            .join("tests/fixtures/command-outputs.json")
            .display()
    )
}

/// The stand-in for the files of actions from other repositories (#851), as a `file://` URL:
/// every commit holds a Node action's `action.yml`.
pub fn action_files_url() -> String {
    format!(
        "file://{}",
        repo_root()
            .join("tests/fixtures/action-files.json")
            .display()
    )
}

/// The stand-in for every server an action's tag or branch resolves on, as a `file://` URL:
/// one fixed commit for every ref, so a test's actions never move unless it writes its own.
pub fn action_refs_url() -> String {
    format!(
        "file://{}",
        repo_root()
            .join("tests/fixtures/action-refs.json")
            .display()
    )
}

/// The stand-in for Node's release index, as a `file://` URL.
pub fn node_dist_url() -> String {
    format!(
        "file://{}",
        repo_root().join("tests/fixtures/node-dist").display()
    )
}

/// A `cigen` command that finds freshly built provider binaries, and resolves floating
/// toolchains, images, action refs, action files and command inputs from `rust_dist_url()`,
/// `node_dist_url()`, `image_digests_url()`, `action_refs_url()`, `action_files_url()` and
/// `command_outputs_url()` (a test can set `CIGEN_RUST_DIST_URL`, `CIGEN_NODE_DIST_URL`,
/// `CIGEN_IMAGE_DIGESTS`, `CIGEN_ACTION_REFS_FILE`, `CIGEN_ACTION_FILES` or
/// `CIGEN_COMMAND_OUTPUTS_FILE` again, or remove the last to run
/// the commands). A command input in a golden fixture (`gh release view`) then gives the same
/// output in every test and on every machine, as the generated steps' `run_step` gives it.
pub fn cigen() -> Command {
    Command::from_std(cigen_std())
}

/// [`cigen`] as a `std::process::Command`, whose program and environment a test can read to run
/// cigen through another program (a shell that sets a limit first).
pub fn cigen_std() -> std::process::Command {
    let mut cmd = std::process::Command::new(assert_cmd::cargo::cargo_bin("cigen"));
    cmd.env("CIGEN_PLUGIN_DIR", plugin_dir())
        .env("CIGEN_RUST_DIST_URL", rust_dist_url())
        .env("CIGEN_NODE_DIST_URL", node_dist_url())
        .env("CIGEN_IMAGE_DIGESTS", image_digests_url())
        .env("CIGEN_ACTION_REFS_FILE", action_refs_url())
        .env("CIGEN_ACTION_FILES", action_files_url())
        .env("CIGEN_COMMAND_OUTPUTS_FILE", command_outputs_url());
    for name in inherited_to_drop(&[]) {
        cmd.env_remove(name);
    }
    cmd
}

/// The variables a test's cigen mustn't inherit, but for `keep` (those the test sets itself).
/// `cigen hash` runs git, and inside a git hook an inherited `GIT_DIR` or `GIT_INDEX_FILE` would
/// point it at this repository instead of the test's. And when the tests run inside GitHub
/// Actions, its `GITHUB_*` would reach the fixture: its `GITHUB_SHA` trips the checkout guard
/// (`cigen::checkout_guard`), since the fixture isn't that commit.
pub fn inherited_to_drop(keep: &[&str]) -> Vec<std::ffi::OsString> {
    std::env::vars_os()
        .map(|(name, _)| name)
        .filter(|name| {
            let text = name.to_string_lossy();
            text.starts_with("GIT_")
                || (text.starts_with("GITHUB_") && !keep.contains(&text.as_ref()))
        })
        .collect()
}

fn build_providers() -> PathBuf {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let mut build = std::process::Command::new(cargo);
    build.arg("build").current_dir(repo_root());
    for package in PROVIDER_PACKAGES {
        build.args(["-p", package]);
    }

    let status = build
        .status()
        .expect("failed to run cargo build for the provider plugins");
    assert!(status.success(), "building the provider plugins failed");

    let dir = assert_cmd::cargo::cargo_bin("cigen")
        .parent()
        .expect("cigen binary has a parent directory")
        .to_path_buf();
    build_starlark(&dir);
    for package in PROVIDER_PACKAGES {
        let provider = package.trim_start_matches("cigen-provider-");
        let binary = dir.join(cigen::plugin::provider_binary(provider));
        assert!(
            binary.exists(),
            "expected provider binary at {}",
            binary.display()
        );
    }
    dir
}

/// Builds `cigen-starlark`, which is outside the workspace, into the directory cigen is in
/// (`<target>/<profile>`).
fn build_starlark(dir: &Path) {
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string());
    let target = dir.parent().expect("the profile directory has a parent");
    let mut build = std::process::Command::new(cargo);
    build
        .args(["build", "--locked", "--manifest-path"])
        .arg(repo_root().join("crates/cigen-starlark/Cargo.toml"))
        .arg("--target-dir")
        .arg(target);
    if dir.file_name().is_some_and(|name| name == "release") {
        build.arg("--release");
    }
    let status = build
        .status()
        .expect("failed to run cargo build for cigen-starlark");
    assert!(status.success(), "building cigen-starlark failed");
    let binary = dir.join(cigen::plugin::starlark_binary());
    assert!(
        binary.exists(),
        "expected cigen-starlark at {}",
        binary.display()
    );
}
