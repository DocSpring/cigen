//! Helpers for the false-skip tests that break a file a step reaches without naming it
//! (`false_skip_recheck.rs`, `false_skip_spellings.rs`): the job runs, the file is made to fail
//! in a second commit that touches no declared input, and the job must run again and fail.

use super::fixture_repo::FixtureRepo;
use super::skip::{TEST_STEP, WORKFLOW, push, simulator};
use super::working_directory::block_step;
use cigen_mockci::Outcome;
use std::os::unix::fs::PermissionsExt;

/// A script that fails.
pub const BROKEN: &str = "#!/bin/sh\necho broken\nexit 1\n";

/// A GitHub job on the runner, where a step with no `shell:` runs bash, so commands may use
/// bash's spellings (`pushd`, `+=`); in a container job GitHub runs them with `sh`. It declares
/// `src/**` and runs `command`, in a repository holding
/// `tools/check.sh` and `extra`. A path ending in `!` is committed executable, and one whose
/// text starts with `-> ` is a link to the path after it.
pub fn fixture(command: &str, extra: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
             image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n{}",
            block_step(command)
        ),
    )
    .write("tools/check.sh", "echo checked\n")
    .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in extra {
        let (path, executable) = match path.strip_suffix('!') {
            Some(path) => (path, true),
            None => (*path, false),
        };
        if let Some(target) = text.strip_prefix("-> ") {
            std::os::unix::fs::symlink(target, repo.path().join(path)).unwrap();
            continue;
        }
        repo.write(path, text);
        if executable {
            let full = repo.path().join(path);
            std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    // A refused step fails `generate` (`strict_inputs`): `breaking_reruns_with` accepts that.
    let _ = repo.try_generate();
    repo
}

/// Runs the job, writes `broken` over `path`, and runs again: the job must do the work again,
/// and fail.
pub fn breaking_reruns(command: &str, extra: &[(&str, &str)], path: &str, broken: &str) {
    breaking_reruns_with(command, extra, path, broken, &[]);
}

/// [`breaking_reruns`] on a runner that has `commands` (a name and its script), as a runner
/// image's tools: a stand-in for a program the machine running the tests may lack.
pub fn breaking_reruns_with(
    command: &str,
    extra: &[(&str, &str)],
    path: &str,
    broken: &str,
    commands: &[(&str, &str)],
) {
    let repo = fixture(command, extra);
    // Under `strict_inputs` a step cigen refuses is an error, so no workflow exists to skip.
    if let Err(error) = repo.try_generate() {
        assert!(error.contains(super::REFUSED), "{command}: {error}");
        return;
    }
    let mut sim = simulator(&repo);
    for (name, script) in commands {
        sim.provide_command(name, script)
            .expect("provide a command");
    }
    let first = sim.run(WORKFLOW, &push(&repo.commit("initial"))).unwrap();
    let job = first.job("test");
    assert_eq!(job.result, Outcome::Success, "{command}\n{first}");
    assert!(job.ran(TEST_STEP), "{first}");
    repo.write(path, broken);
    let run = sim
        .run(WORKFLOW, &push(&repo.commit("break the script")))
        .unwrap();
    let job = run.job("test");
    assert!(
        job.ran(TEST_STEP),
        "false skip: {path} changed\n{command}\n{run}"
    );
    assert_eq!(job.result, Outcome::Failure, "{command}\n{run}");
}

/// [`breaking_reruns`] for a step that reaches `tools/check.sh`.
pub fn reruns(command: &str) {
    breaking_reruns(command, &[], "tools/check.sh", BROKEN);
}

/// A step's own commit, which runs git's hooks.
pub const COMMIT: &str = "git -c user.email=a@b -c user.name=a commit --allow-empty -q -m x";

/// [`breaking_reruns`] for a step that reaches the committed hook `hooks/pre-commit`, which no
/// command names.
pub fn hook_reruns(command: &str) {
    breaking_reruns(
        command,
        &[("hooks/pre-commit!", "#!/bin/sh\necho hook ran\n")],
        "hooks/pre-commit",
        BROKEN,
    );
}

/// Why a job running `command` always runs or is refused (generate's warning or error), or
/// None when it can skip.
pub fn always_runs_warning(command: &str) -> Option<String> {
    super::working_directory::always_runs_warning(&fixture(command, &[]))
}
