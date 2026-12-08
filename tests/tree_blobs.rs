//! Fast defaults, PR 2b: in a sparse checkout, a file planning reads that the checkout left off
//! the disk (skip-worktree) is read from git: the index names its blob, and a partial clone
//! fetches a blob it lacks. Its content counts as a full checkout's would, so the hash is the
//! same, and moves when the file does. One git can't give is never "not there": the hash is a
//! value used once and the job runs.

mod support;

use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

const JOB: &str = "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run: cargo test\n";

/// The patterns a planner's sparse checkout keeps: the config and the job's own inputs.
const KEEP: &[&str] = &["/.cigen/", "/src/"];

/// An origin whose job uses the rust module: `Cargo.toml` and `rust-toolchain.toml` sit outside
/// the sparse set, and the module reads the toolchain file's channel.
fn origin(channel: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", JOB)
        .write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write(
            "rust-toolchain.toml",
            &format!("[toolchain]\nchannel = \"{channel}\"\n"),
        )
        .write("src/lib.rs", "pub fn one() -> u8 { 1 }\n");
    origin.commit("initial");
    serve(&origin);
    origin
}

fn hash_output(dir: &std::path::Path) -> std::process::Output {
    support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap()
}

fn hash(dir: &std::path::Path) -> String {
    let output = hash_output(dir);
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_partial_clone_fetches_the_blob_and_hashes_as_a_full_checkout() {
    let origin = origin("1.80.1");
    let clone = PartialClone::new(&origin, KEEP, true);
    assert!(!clone.path().join("rust-toolchain.toml").exists());
    assert!(
        !clone.has_blob("rust-toolchain.toml"),
        "the clone starts without the blob"
    );
    assert_eq!(hash(origin.path()), hash(&clone.path()));
    assert!(
        clone.has_blob("rust-toolchain.toml"),
        "planning fetched the one it read"
    );
    assert!(
        !clone.has_blob("Cargo.toml"),
        "a file only checked for isn't fetched"
    );
}

#[test]
fn a_full_clone_reads_a_left_out_file_without_the_network() {
    let origin = origin("1.80.1");
    let clone = PartialClone::new(&origin, KEEP, false);
    let full = hash(origin.path());
    drop(origin);
    assert!(!clone.path().join("rust-toolchain.toml").exists());
    assert_eq!(full, hash(&clone.path()));
}

/// The false-skip test: a left-out file's content changes between two commits (in the index and
/// HEAD alike), and the hash moves, as a full checkout's does.
#[test]
fn a_left_out_file_that_changes_moves_the_hash() {
    let origin = origin("1.80.1");
    let clone = PartialClone::new(&origin, KEEP, true);
    let before = hash(&clone.path());
    origin.write("rust-toolchain.toml", "[toolchain]\nchannel = \"1.81.0\"\n");
    origin.commit("bump the toolchain");
    git(&clone.path(), &["pull", "--quiet", "--ff-only"]);
    assert!(!clone.path().join("rust-toolchain.toml").exists());
    let after = hash(&clone.path());
    assert_ne!(before, after, "a changed toolchain file must move the hash");
    assert_eq!(hash(origin.path()), after);
}

/// A blob the fetch can't get (the remote is gone) makes the hash a value used once: two runs
/// differ, so no pass is ever found and the job runs.
#[test]
fn a_blob_the_fetch_cant_get_makes_the_job_run() {
    let origin = origin("1.80.1");
    let clone = PartialClone::new(&origin, KEEP, true);
    drop(origin);
    let once = hash_output(&clone.path());
    assert!(once.status.success(), "{once:?}");
    let stderr = String::from_utf8_lossy(&once.stderr);
    assert!(stderr.contains("rust-toolchain.toml"), "{stderr}");
    assert_ne!(
        once.stdout,
        hash_output(&clone.path()).stdout,
        "a value used once"
    );
}

#[test]
fn the_promisor_remote_must_be_one_remote() {
    let origin = origin("1.80.1");
    let clone = PartialClone::new(&origin, KEEP, true);
    let path = std::path::Path::new("rust-toolchain.toml");
    git(
        &clone.path(),
        &["remote", "add", "mirror", "file:///nowhere"],
    );
    git(&clone.path(), &["config", "remote.mirror.promisor", "true"]);
    let error = cigen::tree::read_to_string(&clone.path(), path).unwrap_err();
    assert!(
        format!("{error:#}").contains("more than one remote"),
        "{error:#}"
    );
    assert!(cigen::tree::is_unreadable(&error));
    for remote in ["mirror", "origin"] {
        git(
            &clone.path(),
            &["config", "--unset", &format!("remote.{remote}.promisor")],
        );
    }
    git(
        &clone.path(),
        &["config", "--unset", "remote.origin.partialclonefilter"],
    );
    let error = cigen::tree::read_to_string(&clone.path(), path).unwrap_err();
    assert!(
        format!("{error:#}").contains("no remote is a promisor"),
        "{error:#}"
    );
}

/// A link the checkout left out is read from git and followed, to another left-out file too; a
/// loop is an error that makes the job run, never a hang.
#[cfg(unix)]
#[test]
fn left_out_links_are_followed_and_a_loop_runs_the_job() {
    let origin = origin("1.80.1");
    std::fs::create_dir_all(origin.path().join("cfg")).unwrap();
    origin.write("data/real.txt", "the real one\n");
    std::os::unix::fs::symlink("../data/real.txt", origin.path().join("cfg/link")).unwrap();
    std::os::unix::fs::symlink("b", origin.path().join("cfg/a")).unwrap();
    std::os::unix::fs::symlink("a", origin.path().join("cfg/b")).unwrap();
    origin.commit("links");
    let clone = PartialClone::new(&origin, KEEP, true);
    let read = |path: &str| cigen::tree::read_to_string(&clone.path(), std::path::Path::new(path));
    assert_eq!(read("cfg/link").unwrap().as_deref(), Some("the real one\n"));
    let error = read("cfg/a").unwrap_err();
    assert!(cigen::tree::is_unreadable(&error), "{error:#}");

    // The toolchain file itself a link into a loop: the job runs.
    std::fs::remove_file(origin.path().join("rust-toolchain.toml")).unwrap();
    std::os::unix::fs::symlink("cfg/a", origin.path().join("rust-toolchain.toml")).unwrap();
    origin.commit("loop the toolchain file");
    git(&clone.path(), &["pull", "--quiet", "--ff-only"]);
    assert_ne!(
        hash(&clone.path()),
        hash(&clone.path()),
        "a value used once"
    );
}
