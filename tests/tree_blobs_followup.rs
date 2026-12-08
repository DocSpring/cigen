//! Fast defaults, PR 2b, round 2 of #466's review: what a sparse checkout can't hash makes the
//! job's hash a value used once, so the job runs instead of skipping on a guess or failing.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, serve};

const RUST_JOB: &str = "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run: cargo test\n";

fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", RUST_JOB)
        .write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/lib.rs", "pub fn one() -> u8 { 1 }\n");
    serve(&origin);
    origin
}

/// `cigen hash --job test` in `dir`: the hash, and what it warned.
fn hash(dir: &Path) -> (String, String) {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
    )
}

/// Asserts the job in `dir` hashes to a value used once, for `why` (in the warning), so it runs.
fn runs(dir: &Path, why: &str) {
    let (first, warned) = hash(dir);
    assert!(
        warned.contains("used once") && warned.contains(why),
        "the hash must be used once because of `{why}`: {warned}"
    );
    assert_ne!(first, hash(dir).0, "a value used once never repeats");
}

/// R01 E: once a left-out `.gitattributes` makes attributes come from `HEAD`, an untracked one
/// on disk would be ignored, though `git add` uses it: a line-ending change in a file it covers
/// would skip. The job runs instead.
#[test]
fn an_untracked_gitattributes_beside_a_left_out_one_makes_the_job_run() {
    let origin = origin();
    origin
        .write("docs/.gitattributes", "*.md text\n")
        .write("src/data.txt", "one\n");
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/", "/Cargo.toml"], true);
    assert!(!clone.path().join("docs/.gitattributes").exists());
    let (settled, _) = hash(&clone.path());
    assert_eq!(
        settled,
        hash(&clone.path()).0,
        "a clean tree hashes the same each time"
    );

    std::fs::write(clone.path().join("src/.gitattributes"), "*.txt -text\n").unwrap();
    std::fs::write(clone.path().join("src/data.txt"), "one\r\n").unwrap();
    runs(&clone.path(), "src/.gitattributes");
}

/// P09: a link among the job's inputs that the sparse checkout left out (with what it points
/// at) can't be hashed there: the job runs, rather than `cigen hash` failing on the missing file.
#[cfg(unix)]
#[test]
fn a_left_out_link_among_the_inputs_makes_the_job_run() {
    let origin = origin();
    origin.write("tc/b.toml", "[toolchain]\nchannel = \"1.80.1\"\n");
    std::os::unix::fs::symlink("b.toml", origin.path().join("tc/a.toml")).unwrap();
    std::os::unix::fs::symlink("tc/a.toml", origin.path().join("rust-toolchain.toml")).unwrap();
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/", "/Cargo.toml"], false);
    assert!(!clone.path().join("rust-toolchain.toml").is_symlink());
    runs(
        &clone.path(),
        "`rust-toolchain.toml` is a symbolic link the sparse checkout left out",
    );
}
