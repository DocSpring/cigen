//! Fast defaults, PR 2b, review of #466: the cases a sparse checkout got wrong. Each compares a
//! sparse clone with a full checkout of the same commit, before and after a change to a file the
//! sparse checkout left out: the sparse hash must move as the full one does, and match it.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

fn origin(job: &str) -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", job)
        .write(
            "Cargo.toml",
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
        )
        .write("src/lib.rs", "pub fn one() -> u8 { 1 }\n");
    serve(&origin);
    origin
}

const RUST_JOB: &str = "modules:\n  - rust\ninputs: \"src/**\"\nsteps:\n  - run: cargo test\n";

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .current_dir(dir)
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Commits `path` with `text` in the origin and pulls it into the clone.
fn change(origin: &FixtureRepo, clone: &PartialClone, path: &str, text: &str) {
    origin.write(path, text);
    origin.commit(&format!("change {path}"));
    git(&clone.path(), &["pull", "--quiet", "--ff-only"]);
}

/// Asserts the clone hashes as the origin does, and returns the hash.
fn same(origin: &FixtureRepo, clone: &PartialClone) -> String {
    let full = hash(origin.path());
    assert_eq!(
        full,
        hash(&clone.path()),
        "the sparse clone must hash as a full checkout"
    );
    full
}

/// p03: a script a step names, left out, still adds the toolchains its commands use: `yarn` in
/// it adds node, so a `yarn.lock` change moves the hash.
#[test]
fn a_left_out_script_a_step_names_still_adds_its_toolchains() {
    let origin =
        origin("toolchains: [rust]\ninputs: \"src/**\"\nsteps:\n  - run: sh scripts/build.sh\n");
    origin
        .write("scripts/build.sh", "#!/bin/sh\nyarn install\ncargo test\n")
        .write(
            "package.json",
            "{\"name\":\"demo\",\"version\":\"1.0.0\"}\n",
        )
        .write(
            "yarn.lock",
            "# yarn lockfile v1\n\nleft-pad@1.0.0:\n  version \"1.0.0\"\n",
        );
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    assert!(!clone.path().join("scripts/build.sh").exists());
    let before = same(&origin, &clone);
    change(
        &origin,
        &clone,
        "yarn.lock",
        "# yarn lockfile v1\n\nleft-pad@1.3.0:\n  version \"1.3.0\"\n",
    );
    assert_ne!(
        before,
        same(&origin, &clone),
        "a yarn.lock change must move the hash"
    );
}

/// p05: in a blobless clone a pull never fetches a left-out `.gitattributes`, so git would read
/// no attributes from it: an eol change must still move the hash, as in a full checkout.
#[test]
fn a_left_out_gitattributes_change_moves_the_hash() {
    let origin = origin(RUST_JOB);
    origin.write(".gitattributes", "*.rs text\n");
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    change(&origin, &clone, ".gitattributes", "*.rs text eol=crlf\n");
    let crlf = same(&origin, &clone);
    change(&origin, &clone, ".gitattributes", "*.rs text eol=lf\n");
    assert_ne!(
        crlf,
        same(&origin, &clone),
        "an eol change must move the hash"
    );
}

/// p01: a tracked link the sparse checkout kept, pointing at a file it left out, reads the
/// target from git: a toolchain bump there moves the hash.
#[cfg(unix)]
#[test]
fn a_kept_link_to_a_left_out_file_reads_the_target() {
    let origin = origin(RUST_JOB);
    origin.write(
        "toolchains/rust.toml",
        "[toolchain]\nchannel = \"1.80.1\"\n",
    );
    std::os::unix::fs::symlink(
        "toolchains/rust.toml",
        origin.path().join("rust-toolchain.toml"),
    )
    .unwrap();
    origin.commit("initial");
    let keep = ["/.cigen/", "/src/", "/rust-toolchain.toml", "/Cargo.toml"];
    let clone = PartialClone::new(&origin, &keep, false);
    assert!(clone.path().join("rust-toolchain.toml").is_symlink());
    assert!(!clone.path().join("toolchains/rust.toml").exists());
    let before = same(&origin, &clone);
    change(
        &origin,
        &clone,
        "toolchains/rust.toml",
        "[toolchain]\nchannel = \"1.81.0\"\n",
    );
    assert_ne!(
        before,
        same(&origin, &clone),
        "a toolchain bump must move the hash"
    );
}

/// p02: an input that is a link to a file the sparse checkout left out hashes that file's
/// content, read from git.
#[cfg(unix)]
#[test]
fn an_input_link_to_a_left_out_file_hashes_the_target() {
    let origin = origin(RUST_JOB);
    origin.write("shared/data.txt", "one\n");
    std::os::unix::fs::symlink("../shared/data.txt", origin.path().join("src/data.txt")).unwrap();
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/", "/Cargo.toml"], false);
    let before = same(&origin, &clone);
    change(&origin, &clone, "shared/data.txt", "two\n");
    assert_ne!(before, same(&origin, &clone), "the link's target changed");
}

/// p07: a workspace of many members a blobless sparse clone left out reads their manifests in
/// one fetch, not one each, and no more git processes than a full checkout.
#[test]
fn a_workspace_left_out_is_fetched_in_one_batch() {
    const MEMBERS: usize = 200;
    let origin = origin("modules:\n  - node\ninputs: \"src/**\"\nsteps:\n  - run: npm test\n");
    origin
        .write(
            "package.json",
            "{\"name\":\"root\",\"private\":true,\"workspaces\":[\"packages/*\"]}\n",
        )
        .write(
            "package-lock.json",
            "{\"name\":\"root\",\"lockfileVersion\":3,\"packages\":{}}\n",
        )
        .write(".node-version", "20.11.0\n");
    for member in 0..MEMBERS {
        origin.write(
            &format!("packages/p{member}/package.json"),
            &format!("{{\"name\":\"p{member}\",\"version\":\"1.0.0\"}}\n"),
        );
    }
    std::fs::remove_file(origin.path().join("Cargo.toml")).unwrap();
    origin.commit("initial");
    let clone = PartialClone::new(&origin, &["/.cigen/", "/src/"], true);
    let traced = |dir: &Path| {
        let trace = tempfile::NamedTempFile::new().unwrap();
        let output = support::cigen()
            .current_dir(dir)
            .args(["hash", "--job", "test"])
            .env("GIT_TRACE", trace.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let text = std::fs::read_to_string(trace.path()).unwrap();
        let count = |what: &str| text.lines().filter(|line| line.contains(what)).count();
        (
            String::from_utf8(output.stdout).unwrap(),
            count("trace: built-in: git fetch"),
            count("trace: built-in: git "),
        )
    };
    let (full, _, full_gits) = traced(origin.path());
    let (sparse, fetches, sparse_gits) = traced(&clone.path());
    assert_eq!(full, sparse);
    // One for the members, and one each for the few files read on their own before them (the
    // root `package.json`, `.node-version`): a number that doesn't grow with the workspace.
    assert!(
        fetches <= 5,
        "{fetches} fetches for {MEMBERS} left-out manifests"
    );
    assert!(
        sparse_gits <= full_gits + 20,
        "{sparse_gits} git processes against a full checkout's {full_gits}"
    );
}
