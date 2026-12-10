//! #602, across steps: `cat ci/hosts >> /etc/hosts` writes text cigen hashes, unless an earlier
//! step rewrote `ci/hosts`; then what it leaves can differ between runs, and the job always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

fn runs(first: &str) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: '{first}'\n          \
             - run: 'cat ci/hosts >> /etc/hosts'\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("ci/hosts", "127.0.0.1 db.local\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).contains(RUNS)
}

#[test]
fn project_text_an_earlier_step_rewrote_always_runs() {
    for first in [
        "curl -sSL https://example.com/h > ci/hosts",
        "curl -sSLo ci/hosts https://example.com/h",
    ] {
        assert!(runs(first), "{first}");
    }
    assert!(!runs("echo ready"));
}
