//! Whether a failing `cd` stops the script decides where it may be after: with errexit (GitHub's
//! `bash -e` and `sh -e`, CircleCI's `bash -eo pipefail`) the script stops, and without it
//! (`shell: bash {0}`, `set +e`, PowerShell) it carries on where it was. And on a runner cigen
//! can't tell is Windows or not, a backslash in a `cd` makes the job always run.

use crate::support;

use support::working_directory::{always_runs_warning, block_step, fixture, job_hash, step};

/// `cd tools/sub; cd ..`: with errexit the script is in `tools`. Without it, a failed first `cd`
/// leaves it at the top, and `cd ..` leaves the project.
const COMMAND: &str = "cd tools/sub; cd ..; sh check.sh";

fn with_shell(shell: &str, command: &str) -> String {
    format!(
        "          - run:\n              name: Run tests\n              shell: {shell}\n              \
         command: '{command}'\n"
    )
}

#[test]
fn with_errexit_a_failed_cd_stops_the_script() {
    for step in [
        step(&format!("'{COMMAND}'")),
        with_shell("bash", COMMAND),
        with_shell("sh", COMMAND),
        with_shell("bash -e {0}", COMMAND),
        with_shell("bash --noprofile --norc -eo pipefail {0}", COMMAND),
    ] {
        assert_eq!(always_runs_warning(&fixture("", "", &step)), None, "{step}");
    }
}

#[test]
fn without_errexit_a_failed_cd_leaves_the_script_where_it_was() {
    for step in [
        with_shell("bash {0}", COMMAND),
        with_shell("sh {0}", COMMAND),
        step(&format!("'set +e; {COMMAND}'")),
        block_step(&format!("set +o errexit\n{COMMAND}")),
    ] {
        let warning = always_runs_warning(&fixture("", "", &step)).expect(&step);
        assert!(warning.contains("`..`"), "{step}: {warning}");
    }
    // `set -e` again turns it back on.
    let step = step(&format!("'set +e; set -e; {COMMAND}'"));
    assert_eq!(always_runs_warning(&fixture("", "", &step)), None);
}

/// A runner from an expression may be Windows, where `tools\sub` is a path, or not, where it's
/// `toolssub`.
#[test]
fn a_backslash_on_a_runner_cigen_cant_tell_always_runs() {
    let config = |step: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ${{{{ matrix.os }}}}\n        inputs: ['src/**']\n        \
             github:\n          strategy:\n            matrix:\n              \
             os: [ubuntu-latest, windows-latest]\n        steps:\n{step}"
        )
    };
    for step in [
        step(r"'cd tools\sub; sh ..\check.sh'"),
        "          - run:\n              name: Run tests\n              command: sh ..\\check.sh\n              \
         working-directory: 'tools\\sub'\n"
            .to_string(),
    ] {
        let repo = support::fixture_repo::FixtureRepo::new();
        repo.write(".cigen/config.yml", &config(&step))
            .write("tools/check.sh", "echo checking\n")
            .write("tools/sub/README.md", "below tools\n")
            .write("src/lib.rs", "pub fn one() {}\n");
        let warning = always_runs_warning(&repo).expect(&step);
        assert!(warning.contains("backslash"), "{step}: {warning}");
    }
    // Without a backslash, both readings agree.
    let hash = |script: &str| {
        job_hash(&[
            (
                "cigen.yml",
                &config(&step("'cd tools/sub && sh ../check.sh'")).replace(".cigen/", ""),
            ),
            ("tools/check.sh", script),
            ("tools/sub/README.md", "below tools\n"),
            ("src/lib.rs", "pub fn one() {}\n"),
        ])
    };
    assert_ne!(hash("echo checking\n"), hash("echo checking harder\n"));
}
