//! `cigen::plugin::state_exclude::STATE_EXCLUDE`, run under `sh -eu` as the steps that put cigen
//! on the runner run it: it adds cigen's state directories to `info/exclude` once each, keeps
//! the user's last line whole, does nothing outside git, and warns rather than fails when it
//! can't write.

use crate::support;

use cigen::plugin::state_exclude::STATE_EXCLUDE;
use std::path::Path;
use std::process::Output;
use support::fixture_repo::FixtureRepo;

const ENTRIES: &str = ".cigen/skip-cache/\n.cigen/cache/\n.cigen/bin/\n";

fn run(dir: &Path) -> Output {
    run_with(dir, &[])
}

fn run_with(dir: &Path, env: &[(&str, &Path)]) -> Output {
    let mut command = std::process::Command::new("sh");
    // The commit hook runs the tests with git's `GIT_DIR` and `GIT_INDEX_FILE` set, which would
    // point the lines' `git` at the outer repository.
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            command.env_remove(name);
        }
    }
    let output = command
        .args(["-euc", STATE_EXCLUDE])
        .envs(env.iter().copied())
        .current_dir(dir)
        .output()
        .expect("run sh");
    assert!(output.status.success(), "{output:?}");
    output
}

fn exclude(repo: &FixtureRepo) -> std::path::PathBuf {
    repo.path().join(".git/info/exclude")
}

#[test]
fn it_adds_each_entry_once() {
    let repo = FixtureRepo::new();
    std::fs::write(exclude(&repo), "# mine\n").unwrap();
    run(repo.path());
    run(repo.path());
    assert_eq!(
        std::fs::read_to_string(exclude(&repo)).unwrap(),
        format!("# mine\n{ENTRIES}")
    );
}

#[test]
fn a_last_line_without_a_newline_stays_whole() {
    let repo = FixtureRepo::new();
    std::fs::write(exclude(&repo), "build/").unwrap();
    run(repo.path());
    assert_eq!(
        std::fs::read_to_string(exclude(&repo)).unwrap(),
        format!("build/\n{ENTRIES}")
    );
}

#[test]
fn it_creates_the_file_and_works_from_a_subdirectory() {
    let repo = FixtureRepo::new();
    let _ = std::fs::remove_file(exclude(&repo));
    std::fs::create_dir_all(repo.path().join("app")).unwrap();
    run(&repo.path().join("app"));
    assert_eq!(std::fs::read_to_string(exclude(&repo)).unwrap(), ENTRIES);
}

#[test]
fn outside_git_it_does_nothing() {
    let dir = tempfile::tempdir().unwrap();
    // The temporary directory may itself be inside a checkout: git stops looking above it.
    let output = run_with(
        dir.path(),
        &[("GIT_CEILING_DIRECTORIES", dir.path().parent().unwrap())],
    );
    assert!(output.stderr.is_empty(), "{output:?}");
    assert!(!dir.path().join(".git").exists());
}

/// Unix only: Windows has no read-only mode bits to set this way.
#[cfg(unix)]
#[test]
fn a_file_it_cant_write_warns_and_the_step_still_passes() {
    use std::os::unix::fs::PermissionsExt;
    let repo = FixtureRepo::new();
    std::fs::write(exclude(&repo), "build/\n").unwrap();
    std::fs::set_permissions(exclude(&repo), std::fs::Permissions::from_mode(0o444)).unwrap();
    // `run` asserts the step passes. Root writes a read-only file anyway, so only check the
    // warning where the write fails.
    let output = run(repo.path());
    let written = std::fs::read_to_string(exclude(&repo)).unwrap();
    if written == "build/\n" {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("couldn't add its state"), "{stderr}");
    }
    std::fs::set_permissions(exclude(&repo), std::fs::Permissions::from_mode(0o644)).unwrap();
}

/// An exclude file written on Windows ends its lines with CRLF. An entry already there still
/// counts, so a rerun adds nothing, and the user's own lines stay as they were.
#[test]
fn an_entry_on_a_crlf_line_isnt_added_again() {
    let repo = FixtureRepo::new();
    let crlf = "# mine\r\n.cigen/skip-cache/\r\n.cigen/cache/\r\n.cigen/bin/\r\n";
    std::fs::write(exclude(&repo), crlf).unwrap();
    run(repo.path());
    run(repo.path());
    assert_eq!(std::fs::read_to_string(exclude(&repo)).unwrap(), crlf);
}

/// Every job that runs cigen carries these lines, inline in some, so they stay short.
#[test]
fn the_lines_stay_short() {
    assert!(STATE_EXCLUDE.len() <= 400, "{} bytes", STATE_EXCLUDE.len());
}
