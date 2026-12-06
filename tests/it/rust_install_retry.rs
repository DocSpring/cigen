//! The `rust` module's install step recovers from a partly installed toolchain (issue #249):
//! when `rustup toolchain install` fails, or leaves a tool that won't run, it uninstalls the
//! toolchain and installs it once more, and fails clearly if that doesn't work either. A fake
//! `rustup` models each failure on its first install.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator};

const INSTALL_STEP: &str = "Install Rust toolchain";

/// A `rustup` whose first `toolchain install` goes wrong the way `$FAKE_RUSTUP_MODE` says:
/// `conflict` fails it, `missing` leaves `cargo` unable to run, and `broken` leaves it so on
/// every install. An uninstall clears a half-installed toolchain. It counts installs in
/// `$RUSTUP_HOME/installs`, and hands everything else to the shared fake (`base-rustup`).
const PARTIAL_RUSTUP: &str = r#"home="${RUSTUP_HOME:?}"
case "$1 $2" in
  "toolchain install")
    count=$(($(cat "$home/installs" 2>/dev/null || echo 0) + 1))
    echo "$count" > "$home/installs"
    if [ "$count" = 1 ] || [ "$FAKE_RUSTUP_MODE" = broken ]; then
      case "$FAKE_RUSTUP_MODE" in
        conflict)
          echo "error: failed to install component: 'clippy-x86_64-unknown-linux-gnu', detected conflict: 'bin/cargo-clippy'" >&2
          exit 1 ;;
        missing|broken) touch "$home/no-cargo" ;;
      esac
    fi
    exec base-rustup "$@" ;;
  "toolchain uninstall")
    rm -f "$home/no-cargo"
    exec base-rustup "$@" ;;
  "run "*)
    if [ "$3" = cargo ] && [ -f "$home/no-cargo" ]; then
      echo "error: 'cargo' is not installed for the toolchain '$2'" >&2
      exit 1
    fi
    echo "$3 1.0.0" ;;
  *) exec base-rustup "$@" ;;
esac
"#;

fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "modules:\n  - rust: { components: [clippy] }\ninputs: \"src/**\"\nsteps:\n  - run:\n      \
             name: Run tests\n      command: cargo test\n",
        )
        .write("Cargo.toml", "[package]\nname = \"fixture\"\n")
        .write("Cargo.lock", "version = 4\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    repo
}

fn run(mode: &str) -> (RunReport, String) {
    let repo = project();
    let mut sim = simulator(&repo);
    let home = sim.scratch_dir("rustup").unwrap();
    sim.stub_action("Swatinem/rust-cache", [])
        .provide_command("base-rustup", support::FAKE_RUSTUP)
        .unwrap()
        .provide_command("rustup", PARTIAL_RUSTUP)
        .unwrap()
        .provide_command("cargo", "echo \"cargo $*\"\n")
        .unwrap()
        .runner_env("RUSTUP_HOME", &home.to_string_lossy())
        .runner_env("FAKE_RUSTUP_MODE", mode);
    let sha = repo.commit("initial");
    let report = sim.run(WORKFLOW, &push(&sha)).unwrap();
    let installs = std::fs::read_to_string(home.join("installs")).unwrap_or_default();
    (report, installs.trim().to_string())
}

#[test]
fn a_conflicting_install_is_retried_after_an_uninstall() {
    let (report, installs) = run("conflict");
    let job = report.job("test");
    assert_eq!(job.result, Outcome::Success, "{report}");
    assert_eq!(installs, "2", "{report}");
    let log = &job.step(INSTALL_STEP).log;
    assert!(log.contains("didn't install whole"), "{report}");
    assert!(
        log.contains("rustup toolchain uninstall stable"),
        "{report}"
    );
    assert!(job.ran("Run tests"), "{report}");
}

#[test]
fn an_install_that_leaves_cargo_missing_is_retried() {
    let (report, installs) = run("missing");
    let job = report.job("test");
    assert_eq!(job.result, Outcome::Success, "{report}");
    assert_eq!(installs, "2", "{report}");
    assert!(job.ran("Run tests"), "{report}");
}

#[test]
fn a_toolchain_that_never_installs_whole_fails_the_step_clearly() {
    let (report, installs) = run("broken");
    let job = report.job("test");
    assert_eq!(job.result, Outcome::Failure, "{report}");
    assert_eq!(installs, "2", "it tries exactly twice\n{report}");
    assert!(
        job.step(INSTALL_STEP)
            .log
            .contains("still isn't installed whole after a second attempt"),
        "{report}"
    );
    assert!(!job.ran("Run tests"), "{report}");
}

#[test]
fn a_whole_install_runs_once() {
    let (report, installs) = run("none");
    assert_eq!(report.job("test").result, Outcome::Success, "{report}");
    assert_eq!(installs, "1", "{report}");
    assert!(
        !report
            .job("test")
            .step(INSTALL_STEP)
            .log
            .contains("didn't install whole"),
        "{report}"
    );
}
