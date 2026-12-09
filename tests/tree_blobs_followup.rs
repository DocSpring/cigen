//! Fast defaults, PR 2b, round 2 of #466's review: what a sparse checkout can't hash makes the
//! job's hash a value used once, so the job runs instead of skipping on a guess or failing.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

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

/// P09: a link among the job's inputs that the sparse checkout left out, with the chain of
/// links and the file it leads to, is hashed from git: the hash is a full checkout's, where it
/// once made `cigen hash` fail on the missing file.
#[cfg(unix)]
#[test]
fn a_left_out_link_among_the_inputs_hashes_as_in_a_full_checkout() {
    let origin = origin();
    origin.write("tc/b.toml", "[toolchain]\nchannel = \"1.80.1\"\n");
    std::os::unix::fs::symlink("b.toml", origin.path().join("tc/a.toml")).unwrap();
    std::os::unix::fs::symlink("tc/a.toml", origin.path().join("rust-toolchain.toml")).unwrap();
    origin.commit("initial");
    let sparse = PartialClone::new(&origin, &["/.cigen/", "/src/", "/Cargo.toml"], false);
    assert!(!sparse.path().join("rust-toolchain.toml").is_symlink());
    let full = PartialClone::new(&origin, &["/*"], false);
    let (hash_sparse, warned) = hash(&sparse.path());
    assert!(!warned.contains("used once"), "{warned}");
    assert_eq!(hash_sparse, hash(&full.path()).0);
}

/// D1 and D2 from #466's round 2: with the root `.gitattributes` left out, a staged change to
/// another `.gitattributes`, or an index-only change to the left-out one, means cigen can't tell
/// which attributes `git add` would use: the job runs.
#[test]
fn a_gitattributes_change_only_in_the_index_makes_the_job_run() {
    let origin = origin();
    origin
        .write(".gitattributes", "* text=auto\n")
        .write("src/.gitattributes", "*.rs text\n");
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/", "/Cargo.toml"], true);
    let dir = clone.path();
    assert!(!dir.join(".gitattributes").exists());
    let (settled, _) = hash(&dir);
    assert_eq!(
        settled,
        hash(&dir).0,
        "a clean tree hashes the same each time"
    );

    // D1: a staged change to a `.gitattributes` the sparse checkout kept.
    std::fs::write(dir.join("src/.gitattributes"), "*.rs -text\n").unwrap();
    git(&dir, &["add", "src/.gitattributes"]);
    runs(&dir, "differs from HEAD's");
    git(&dir, &["reset", "--quiet", "--hard"]);

    // D2: the left-out one changed in the index only, still skip-worktree.
    let blob_file = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(blob_file.path(), "* -text\n").unwrap();
    let blob = git(
        &dir,
        &["hash-object", "-w", &blob_file.path().display().to_string()],
    );
    let info = format!("100644,{},.gitattributes", blob.trim());
    git(&dir, &["update-index", "--cacheinfo", &info]);
    git(&dir, &["update-index", "--skip-worktree", ".gitattributes"]);
    assert!(!dir.join(".gitattributes").exists());
    runs(&dir, "differs from HEAD's");
}
