//! #564: a program cigen doesn't model as a writer (`mkdir`, `touch`, `chmod`, `rm`, …) may
//! change the files it names. From a folder, `cd tools/sub && mkdir -p ../../../y` makes a
//! folder outside the checkout with no copy, link or redirection in sight, and the job skipped.
//! A path such a program names that leaves the project now makes the job always run, unless it's
//! in a temporary directory or a log or report in the home directory, as other writes are.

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

#[test]
fn a_path_outside_the_project_from_a_folder_always_runs() {
    for command in [
        "mkdir -p ../../../y",
        "touch ../../../y",
        "chmod +x ../../../y",
        "rm -f ../../../y",
        "rmdir ../../../y",
        "chown me ../../../y",
        "mkfifo ../../../y",
        "setfacl -m u:me:r ../../../y",
        "mktemp -p ../../..",
    ] {
        let explained = explained(&fixture(
            "",
            "",
            &step(&format!("'cd tools/sub && {command}'")),
        ));
        assert!(explained.contains(RUNS), "{command}: {explained}");
    }
}

#[test]
fn an_absolute_or_home_path_outside_the_project_always_runs() {
    for command in [
        "touch /etc/y",
        "chmod +x ~/.local/bin/x",
        "mkdir -p /usr/local/y",
    ] {
        let explained = explained(&fixture("", "", &step(&format!("'{command}'"))));
        assert!(explained.contains(RUNS), "{command}: {explained}");
    }
}

#[test]
fn a_path_in_the_project_or_a_temporary_directory_skips() {
    for command in [
        "cd tools/sub && mkdir -p ../y",
        "cd tools/sub && touch ../../y",
        "mkdir -p /tmp/y",
        "touch $RUNNER_TEMP/y",
        "cd tools/sub && cat ../../../y",
    ] {
        let explained = explained(&fixture("", "", &step(&format!("'{command}'"))));
        assert!(!explained.contains(RUNS), "{command}: {explained}");
    }
}
