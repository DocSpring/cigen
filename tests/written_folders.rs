//! #621, end to end: a step downloads into a folder under `$RUNNER_TEMP`, and a later step hands
//! that folder to a project script, which may run what's in it. The job always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// The job always runs, whatever refuses it.
const RUNS: &str = "this hash is used once";

fn explained(second: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: 'curl -fsSL -o \"$RUNNER_TEMP/dl/x.sh\" \
             https://example.com/x.sh'\n          - run: '{second}'\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn a_later_step_given_the_folder_a_download_filled_always_runs() {
    for second in [
        "tools/check.sh \"$RUNNER_TEMP/dl\"",
        "tools/check.sh \"${RUNNER_TEMP}/dl\"",
        "tools/check.sh \"$RUNNER_TEMP/dl/x.sh\"",
        "tools/check.sh \"$RUNNER_TEMP/dl/\"",
    ] {
        assert!(explained(second).contains(RUNS), "{second}");
    }
    // A known place the download didn't fill is read (#618), and so is a neighbour's name.
    for second in [
        "tools/check.sh \"$RUNNER_TEMP/other\"",
        "tools/check.sh \"$RUNNER_TEMP/dl2\"",
    ] {
        assert!(!explained(second).contains(RUNS), "{second}");
    }
}
