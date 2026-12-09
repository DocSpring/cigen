//! #514's review: two things a sparse planner read from disk only, so their jobs always ran (a
//! value used once) where a full checkout skipped them. A local action whose steps run a file
//! through `$GITHUB_ACTION_PATH`, with the action's folder left out, and a step's script reached
//! through a link at the root (`bin -> scripts`) to a folder left out. Both now resolve from git
//! as a full checkout would: the sparse hash equals the full one, and a change to the file the
//! job runs moves it.
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

const SCRIPT_JOB: &str = "inputs: \"docs/**\"\nsteps:\n  - run: sh bin/run.sh\n";
const ACTION_JOB: &str = "inputs: \"docs/**\"\nsteps:\n  - uses: $/.github/actions/check\n";
const ACTION: &str = "runs:\n  using: composite\n  steps:\n    - run: sh \"$GITHUB_ACTION_PATH/run.sh\" x\n      shell: sh\n";

/// What the planner's checkout keeps: the config, and `bin`, a link at the root (cone mode
/// checks out the root's files). The folders `bin` and the action lead to are left out.
const SPARSE: &[&str] = &["/.cigen/", "/bin"];

fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/script.yml", SCRIPT_JOB)
        .write(".cigen/workflows/ci/jobs/action.yml", ACTION_JOB)
        .write("docs/readme.md", "docs\n")
        .write("scripts/run.sh", "echo run v1\n")
        .write(".github/actions/check/action.yml", ACTION)
        .write(".github/actions/check/run.sh", "echo check v1\n");
    symlink("scripts", origin.path().join("bin")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// `cigen hash --job <job>` in `dir`: the hash, and what it warned.
fn hash(dir: &Path, job: &str) -> (String, String) {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", job])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// The full and sparse hashes of `job`, the sparse one warning of nothing.
fn both(origin: &FixtureRepo, job: &str) -> (String, String) {
    both_with(origin, job, SPARSE)
}

/// [`both`], the sparse checkout keeping `keep`.
fn both_with(origin: &FixtureRepo, job: &str, keep: &[&str]) -> (String, String) {
    let full = PartialClone::new(origin, &["/*"], false);
    let sparse = PartialClone::new(origin, keep, true);
    let dir = sparse.path();
    assert!(!dir.join("scripts").exists() && !dir.join(".github").exists());
    let (sparse_hash, warned) = hash(&dir, job);
    assert!(!warned.contains("used once"), "{job}: {warned}");
    (hash(&full.path(), job).0, sparse_hash)
}

#[test]
fn a_step_script_through_a_link_to_a_left_out_folder_hashes_as_in_full() {
    let origin = origin();
    let (full, sparse) = both(&origin, "script");
    assert_eq!(full, sparse);
    origin.write(".github/actions/check/run.sh", "echo check v2\n");
    origin.commit("action script");
    let (full_after, sparse_after) = both(&origin, "action");
    assert_eq!(full_after, sparse_after);
    assert_ne!(
        sparse, sparse_after,
        "editing the action's script moves the sparse hash"
    );
}

#[test]
fn a_left_out_local_action_using_its_action_path_hashes_as_in_full() {
    let origin = origin();
    let (full, sparse) = both(&origin, "action");
    assert_eq!(full, sparse);
    origin.write(".github/actions/check/run.sh", "echo check v2\n");
    origin.commit("action script");
    let (full_after, sparse_after) = both(&origin, "action");
    assert_eq!(full_after, sparse_after);
    assert_ne!(
        sparse, sparse_after,
        "editing the action's script moves the sparse hash"
    );
}

/// The link itself left out too: it's read from git, and the script is the same file.
#[test]
fn a_step_script_through_a_left_out_link_hashes_as_in_full() {
    let origin = origin();
    let (full, sparse) = both_with(&origin, "script", &["/.cigen/"]);
    assert_eq!(full, sparse);
    origin.write("scripts/run.sh", "echo run v2\n");
    origin.commit("script");
    let (full_after, sparse_after) = both_with(&origin, "script", &["/.cigen/"]);
    assert_eq!(full_after, sparse_after);
    assert_ne!(sparse, sparse_after);
}

/// A link at the root to a folder outside the repository is still a link out: the job runs.
#[test]
fn a_link_out_of_the_repository_still_makes_the_job_run() {
    let origin = origin();
    std::fs::remove_file(origin.path().join("bin")).unwrap();
    symlink("../../outside", origin.path().join("bin")).unwrap();
    git(origin.path(), &["add", "--all"]);
    origin.commit("outside");
    let sparse = PartialClone::new(&origin, SPARSE, true);
    let (first, warned) = hash(&sparse.path(), "script");
    assert!(warned.contains("used once"), "{warned}");
    assert_ne!(first, hash(&sparse.path(), "script").0);
}

/// The safety net under every reader: a path through a link whose target the sparse checkout
/// left out is unreadable, never "no such file", so a reader that names it makes the job run.
#[test]
fn a_path_through_a_link_to_a_left_out_file_is_unreadable_not_missing() {
    let origin = origin();
    let sparse = PartialClone::new(&origin, SPARSE, true);
    let dir = sparse.path();
    let error = cigen::tree::is_file(&dir, Path::new("bin/run.sh")).unwrap_err();
    assert!(cigen::tree::is_unreadable(&error), "{error:#}");
    assert!(!cigen::tree::is_file(&dir, Path::new("bin/none.sh")).unwrap());
}
