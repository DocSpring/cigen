//! A tracked link a sparse checkout left off the disk is hashed from git: its text from its
//! blob, and where it leads through the index, so the job's hash is the one a full checkout
//! gives. Before, such a link made the hash a value used once, and a sparse planner never
//! skipped a job whose inputs had one (Vite's lint job has six).
#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;
use support::partial_clone::{PartialClone, git, serve};

const JOB: &str = "inputs: \"links/**\"\nsteps:\n  - run: ls links\n";

/// What the sparse checkout keeps: the config, and none of the files the links lead to.
const SPARSE: &[&str] = &["/.cigen/"];

/// Every shape of link: to a file, to a directory (with a link inside it), a chain, one through
/// a directory link, one that leaves the repository, and one that leads nowhere.
fn origin() -> FixtureRepo {
    let origin = FixtureRepo::new();
    origin
        .write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", JOB)
        .write("data/a.txt", "one\n")
        .write("data/b.txt", "two\n")
        .write("data/dir/c.txt", "three\n")
        .write("data/dir/sub/d.txt", "four\n");
    let at = |path: &str| origin.path().join(path);
    std::fs::create_dir_all(at("links")).unwrap();
    symlink("../a.txt", at("data/dir/inner")).unwrap();
    symlink("../data/a.txt", at("links/file")).unwrap();
    symlink("../data/dir", at("links/dir")).unwrap();
    symlink("file", at("links/chain")).unwrap();
    symlink("dir/sub/d.txt", at("links/through")).unwrap();
    symlink("../../escape.txt", at("links/outside")).unwrap();
    symlink("../nowhere.txt", at("links/dangling")).unwrap();
    serve(&origin);
    origin.commit("initial");
    origin
}

/// A checkout of `origin`: full, or sparse and blobless. The file `../escape.txt` that
/// `links/outside` leads to exists beside each, so that link leaves the repository for a file.
fn checkout(origin: &FixtureRepo, sparse: bool) -> PartialClone {
    let clone = if sparse {
        PartialClone::new(origin, SPARSE, true)
    } else {
        PartialClone::new(origin, &["/*"], false)
    };
    std::fs::write(clone.dir.path().join("escape.txt"), "outside\n").unwrap();
    clone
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

/// The hash of a sparse checkout, which must warn of nothing (no value used once).
fn settled(dir: &Path) -> String {
    let (hash, warned) = hash(dir);
    assert!(!warned.contains("used once"), "{warned}");
    hash
}

/// Commits a change made by `change` in `origin`, and returns a fresh sparse checkout of it.
fn sparse_after(origin: &FixtureRepo, change: impl FnOnce(&Path)) -> PartialClone {
    change(origin.path());
    git(origin.path(), &["add", "--all"]);
    origin.commit("change");
    checkout(origin, true)
}

fn retarget(origin: &Path, link: &str, to: &str) {
    std::fs::remove_file(origin.join(link)).unwrap();
    symlink(to, origin.join(link)).unwrap();
}

#[test]
fn a_sparse_checkout_hashes_left_out_links_as_a_full_checkout_does() {
    let origin = origin();
    let full = checkout(&origin, false);
    let sparse = checkout(&origin, true);
    assert!(full.path().join("links/dir").is_symlink());
    assert!(!sparse.path().join("links").exists());
    assert!(!sparse.path().join("data").exists());
    assert_eq!(hash(&full.path()).0, settled(&sparse.path()));
    assert!(
        !sparse.has_blob("data/dir/c.txt") || !sparse.has_blob("data/b.txt"),
        "the test must start without every blob"
    );
}

/// The coordinator's list for this PR: in sparse mode, retargeting a left-out link, or editing
/// what one reaches (a directory link's contents included), moves the hash.
#[test]
fn in_a_sparse_checkout_a_left_out_links_target_and_what_it_reaches_move_the_hash() {
    let origin = origin();
    let mut seen = vec![settled(&checkout(&origin, true).path())];
    let mut moved = |what: &str, change: &dyn Fn(&Path)| {
        let hash = settled(&sparse_after(&origin, change).path());
        assert!(!seen.contains(&hash), "{what} must move the hash");
        seen.push(hash);
    };
    moved("retargeting a file link", &|o| {
        retarget(o, "links/file", "../data/b.txt")
    });
    moved("editing the file a chain reaches", &|o| {
        std::fs::write(o.join("data/b.txt"), "two, edited\n").unwrap()
    });
    moved("editing a file in a linked directory", &|o| {
        std::fs::write(o.join("data/dir/sub/d.txt"), "four, edited\n").unwrap()
    });
    moved("adding a file to a linked directory", &|o| {
        std::fs::write(o.join("data/dir/e.txt"), "five\n").unwrap()
    });
    moved(
        "editing what a link inside a linked directory reaches",
        &|o| std::fs::write(o.join("data/a.txt"), "one, edited\n").unwrap(),
    );
    moved("retargeting a link inside a linked directory", &|o| {
        retarget(o, "data/dir/inner", "../b.txt")
    });
    moved("retargeting the directory link", &|o| {
        retarget(o, "links/dir", "../data/dir/sub")
    });
    moved("retargeting a dangling link", &|o| {
        retarget(o, "links/dangling", "../elsewhere.txt")
    });
    moved("retargeting a link out of the repository", &|o| {
        retarget(o, "links/outside", "../../escape-two.txt")
    });
}

/// After each change, the sparse checkout's hash is still the full checkout's.
#[test]
fn after_changes_to_links_sparse_and_full_still_agree() {
    let origin = origin();
    retarget(origin.path(), "links/chain", "dir/inner");
    retarget(origin.path(), "links/dangling", "dir/missing.txt");
    std::fs::write(origin.path().join("data/dir/sub/d.txt"), "four, edited\n").unwrap();
    git(origin.path(), &["add", "--all"]);
    origin.commit("change");
    let full = checkout(&origin, false);
    let sparse = checkout(&origin, true);
    assert_eq!(hash(&full.path()).0, settled(&sparse.path()));
}

/// A left-out link whose blob can't be had (the remote is gone) can't be hashed: the hash is
/// a value used once, so the job runs.
#[test]
fn a_left_out_link_git_cant_give_makes_the_job_run() {
    let origin = origin();
    let sparse = checkout(&origin, true);
    let dir = sparse.path();
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "origin",
            "file:///nonexistent/cigen-origin",
        ],
    );
    let (first, warned) = hash(&dir);
    assert!(warned.contains("used once"), "{warned}");
    assert_ne!(first, hash(&dir).0, "a value used once never repeats");
}

/// #502's review: a link's target hashes as an input file does, by blob ID and the attributes
/// that decide its checkout bytes, on disk or left out alike. An eol change in `.gitattributes`
/// moves the full hash, and the sparse one with it, equal to it before and after.
#[test]
fn an_attribute_change_on_what_a_link_reaches_moves_the_sparse_hash_with_the_full_one() {
    let cases: [(&str, &[&str], &str); 4] = [
        ("a left-out file link", SPARSE, "data/a.txt text eol=crlf\n"),
        (
            "a left-out directory link",
            SPARSE,
            "data/dir/** text eol=crlf\n",
        ),
        (
            "attributes in the sparse set",
            &["/.cigen/", "/.gitattributes"],
            "data/a.txt text eol=crlf\n",
        ),
        (
            "a link on disk to a left-out file",
            &["/.cigen/", "/links/"],
            "data/a.txt text eol=crlf\n",
        ),
    ];
    for (what, keep, attributes) in cases {
        let origin = origin();
        let hashes = |origin: &FixtureRepo| {
            let full = checkout(origin, false);
            let sparse = PartialClone::new(origin, keep, true);
            std::fs::write(sparse.dir.path().join("escape.txt"), "outside\n").unwrap();
            (hash(&full.path()).0, settled(&sparse.path()))
        };
        let (full_before, sparse_before) = hashes(&origin);
        assert_eq!(full_before, sparse_before, "{what}: before");
        origin.write(".gitattributes", attributes);
        origin.commit("eol");
        let (full_after, sparse_after) = hashes(&origin);
        assert_ne!(
            full_before, full_after,
            "{what}: the eol change moves the full hash"
        );
        assert_eq!(full_after, sparse_after, "{what}: after");
    }
}

/// A link on disk whose walk goes through a left-out link git can't give: resolving it fails
/// `Unreadable`, so the job runs, though the link's own text is on disk.
#[test]
fn a_link_through_a_left_out_link_git_cant_give_makes_the_job_run() {
    let origin = origin();
    symlink("../links/file", origin.path().join("data/via")).unwrap();
    origin.write(
        ".cigen/workflows/ci/jobs/test.yml",
        "inputs: \"data/via\"\nsteps:\n  - run: ls\n",
    );
    origin.commit("via");
    let sparse = PartialClone::new(&origin, &["/.cigen/", "/data/"], true);
    let dir = sparse.path();
    assert!(dir.join("data/via").is_symlink() && !dir.join("links").exists());
    git(
        &dir,
        &[
            "remote",
            "set-url",
            "origin",
            "file:///nonexistent/cigen-origin",
        ],
    );
    let (first, warned) = hash(&dir);
    assert!(warned.contains("used once"), "{warned}");
    assert_ne!(first, hash(&dir).0, "a value used once never repeats");
}

/// The blobs a sparse hash needs come in a fetch per round, not one per link: the left-out
/// `.gitattributes` when the first file is hashed, then the job's left-out links together, then
/// the links under the directories those links lead to. Before, each link fetched its own blob
/// (nine here, seven for Vite's lint job).
#[test]
fn left_out_links_and_attributes_come_in_one_fetch_per_round() {
    let origin = origin();
    origin.write("data/.gitattributes", "*.txt text\n");
    // A second link under `data/dir`, so its round fetches two links together.
    symlink("../b.txt", origin.path().join("data/dir/inner2")).unwrap();
    git(origin.path(), &["add", "--all"]);
    origin.commit("attributes");
    let sparse = checkout(&origin, true);
    let trace = tempfile::NamedTempFile::new().unwrap();
    let output = support::cigen()
        .current_dir(sparse.path())
        .args(["hash", "--job", "test"])
        .env("GIT_TRACE", trace.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = std::fs::read_to_string(trace.path()).unwrap();
    let fetches = text
        .lines()
        .filter(|line| line.contains("trace: built-in: git fetch"))
        .count();
    // The attributes, the job's links, then `data/dir`'s two links.
    assert_eq!(fetches, 3, "{text}");
    let full = checkout(&origin, false);
    assert_eq!(hash(&full.path()).0, settled(&sparse.path()));
}
