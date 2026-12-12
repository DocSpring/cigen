//! #703: `cigen generate` once ran git twice for every word of a step's command (a
//! `git ls-files` and a `git rev-parse` per word it looked up), so a config with long run steps
//! took minutes: 96 jobs with a 1,600-character command took 75 seconds in a debug build, and
//! the time grew with the jobs times the words. This test fails if generate runs git more often
//! for long steps than for short ones. It counts git calls rather than timing runs, so a busy
//! machine can't fail it.

#![cfg(unix)]

mod support;

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use support::fixture_repo::FixtureRepo;

const JOBS: usize = 24;

/// A project of `JOBS` jobs whose one run step's command is `make test` and `words` copies of
/// ` --verbose`.
fn project(words: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n");
    let padding = " --verbose".repeat(words);
    for index in 0..JOBS {
        repo.write(&format!("src/part_{index:03}/lib.rs"), "pub fn f() {}\n")
            .write(
                &format!(".cigen/workflows/ci/jobs/test_{index:03}.yml"),
                &format!(
                    "inputs: [\"src/part_{index:03}/**\"]\nsteps:\n  - run:\n      name: Run tests\n      \
                     command: make test PART={index:03}{padding}\n"
                ),
            );
    }
    repo.commit("project");
    repo
}

/// The real git on `PATH`.
fn real_git() -> PathBuf {
    let path = std::env::var_os("PATH").expect("PATH is set");
    std::env::split_paths(&path)
        .map(|dir| dir.join("git"))
        .find(|git| git.is_file())
        .expect("git on PATH")
}

/// Runs `cigen generate` in `repo` with a `git` first on `PATH` that logs each call, and returns
/// how many times cigen (and its provider) ran git.
fn git_calls(repo: &FixtureRepo) -> usize {
    let shim = tempfile::tempdir().unwrap();
    let log = shim.path().join("calls");
    let script = format!(
        "#!/bin/sh\necho call >> '{}'\nexec '{}' \"$@\"\n",
        log.display(),
        real_git().display()
    );
    let git = shim.path().join("git");
    std::fs::write(&git, script).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::join_paths(
        std::iter::once(shim.path().to_path_buf())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
    )
    .unwrap();
    generate(repo.path(), Some(&path));
    std::fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .count()
}

fn generate(dir: &Path, path: Option<&std::ffi::OsStr>) {
    let mut command = support::cigen();
    command
        .args(["generate", "--config", ".cigen"])
        .current_dir(dir);
    if let Some(path) = path {
        command.env("PATH", path);
    }
    command.assert().success();
}

#[test]
fn generate_runs_git_no_more_often_for_long_steps() {
    let short = git_calls(&project(0));
    let long = git_calls(&project(160));
    // The same jobs, inputs and files: only the commands' length differs, so git runs as often.
    // Before the fix the long steps ran git about 8,000 times more for these 24 jobs.
    assert!(
        long <= short + JOBS,
        "generate ran git {long} times with long steps and {short} with short ones"
    );
}
