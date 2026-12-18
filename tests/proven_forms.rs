//! #613: common steps the strict reader proves harmless now skip, each beside a risky neighbour
//! it still refuses (`explain` says its hash is used once).

mod support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::{fixture, step};

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

fn explained(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn runs(command: &str) -> bool {
    let repo = fixture("", "", &step(&format!("'{command}'")));
    // The script some commands run, so a missing file isn't what makes them run.
    repo.write("scripts/collect-skills", "echo collecting\n");
    explained(&repo).contains(RUNS)
}

#[test]
fn a_checksum_check_of_a_download_a_lookup_and_a_known_place_skip() {
    for command in [
        "echo \"abc  $RUNNER_TEMP/tool.tar.gz\" | sha256sum -c",
        "echo \"abc  /tmp/tool.tar.gz\" | shasum -a 256 -c",
        "command -v tmux || sudo apt-get install -y -q tmux",
        "scripts/collect-skills \"$RUNNER_TEMP/skills\"",
        // A digest of the pipe opens nothing (#771).
        "echo x | sha256sum",
        "cat vendor/SHA256SUMS | shasum -a 256",
    ] {
        assert!(!runs(command), "{command}");
    }
}

#[test]
fn their_risky_neighbours_always_run() {
    for command in [
        "echo x | sha256sum | sh",
        "cat vendor/SHA256SUMS | sha256sum -c",
        "cat vendor/SHA256SUMS | shasum --check",
        "echo \"abc  vendor/tool.bin\" | sha256sum -c",
        "scripts/collect-skills \"$RUNNER_TEMP\"/*.sh",
        "docker run --rm -v \"$PWD/apps/mobile:/w\" img /w/core/scripts/test.sh",
        "command ls",
        "$D/collect-skills out",
        "scripts/collect-skills \"$OUT/skills\"",
        "docker run --rm -v \"$X/apps:/w\" img true",
        "docker run --rm -v \"$PWD/apps:/w\" -w /w/core img make",
    ] {
        assert!(runs(command), "{command}");
    }
}
