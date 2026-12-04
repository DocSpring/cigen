//! Tracked symlinks in a job's inputs (#97). git tracks a link's text, and the job reads what it
//! points at, so the hash covers both: re-pointing a link, changing the file it points at (even
//! outside the job's inputs) or adding a file under a directory it points at reruns the job. A
//! dangling link or one that leaves the project hashes by its text, and a loop terminates.
//! Hashing never fails on a link. The same inside a git repository and outside one.

#![cfg(unix)]

mod support;

use std::os::unix::fs::symlink;
use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      check:\n        image: ubuntu-latest\n        inputs: [\"src/**\"]\n        steps:\n          - run: make check\n";

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "check"])
        .current_dir(dir)
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn write(dir: &Path, path: &str, contents: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    std::fs::write(full, contents).unwrap();
}

fn link(dir: &Path, path: &str, target: &str) {
    let full = dir.join(path);
    std::fs::create_dir_all(full.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&full);
    symlink(target, full).unwrap();
}

/// `src/` (the job's input) holds a link to a file and a link to a directory, both outside it.
fn tree(dir: &Path) {
    write(dir, "cigen.yml", CONFIG);
    write(dir, "src/lib.rs", "lib");
    write(dir, "shared/data.txt", "one");
    write(dir, "shared/other.txt", "other");
    write(dir, "fixtures/a.txt", "a");
    link(dir, "src/data", "../shared/data.txt");
    link(dir, "src/fixtures", "../fixtures");
}

/// Hashes before and after `change`, in a git repository with everything tracked and in a plain
/// directory, and says whether the hash changed in each.
fn changes_hash(change: impl Fn(&Path)) -> (bool, bool) {
    let repo = FixtureRepo::new();
    tree(repo.path());
    repo.commit("tree");
    let before = hash(repo.path());
    change(repo.path());
    repo.commit("change");
    let in_git = before != hash(repo.path());

    let dir = tempfile::tempdir().unwrap();
    tree(dir.path());
    let before = hash(dir.path());
    change(dir.path());
    let outside_git = before != hash(dir.path());
    (in_git, outside_git)
}

#[test]
fn links_to_a_file_and_a_directory_hash() {
    let repo = FixtureRepo::new();
    tree(repo.path());
    repo.commit("tree");
    let first = hash(repo.path());
    assert_eq!(first, hash(repo.path()), "the hash is stable");
}

#[test]
fn re_pointing_a_link_changes_the_hash() {
    assert_eq!(
        changes_hash(|dir| link(dir, "src/data", "../shared/other.txt")),
        (true, true)
    );
    assert_eq!(
        changes_hash(|dir| link(dir, "src/fixtures", "../shared")),
        (true, true)
    );
}

#[test]
fn changing_the_file_a_link_points_at_changes_the_hash() {
    // `shared/` isn't in the job's inputs; only the link in `src/` is.
    assert_eq!(
        changes_hash(|dir| write(dir, "shared/data.txt", "two")),
        (true, true)
    );
    assert_eq!(
        changes_hash(|dir| write(dir, "fixtures/a.txt", "changed")),
        (true, true)
    );
}

#[test]
fn adding_a_file_under_a_linked_directory_changes_the_hash() {
    assert_eq!(
        changes_hash(|dir| write(dir, "fixtures/b.txt", "b")),
        (true, true)
    );
}

#[test]
fn a_dangling_link_and_one_outside_the_project_hash_by_their_text() {
    let outside = tempfile::tempdir().unwrap();
    write(outside.path(), "secret.txt", "outside");
    let outside_file = outside.path().join("secret.txt");
    let outside_file = outside_file.to_str().unwrap().to_string();
    assert_eq!(
        changes_hash(|dir| link(dir, "src/missing", "../nowhere.txt")),
        (true, true),
        "adding a dangling link"
    );
    assert_eq!(
        changes_hash(|dir| link(dir, "src/outside", &outside_file)),
        (true, true),
        "adding a link that leaves the project"
    );

    // Re-pointing a dangling link changes the hash; a file outside the project doesn't count.
    let repo = FixtureRepo::new();
    tree(repo.path());
    link(repo.path(), "src/missing", "../nowhere.txt");
    link(repo.path(), "src/outside", &outside_file);
    repo.commit("tree");
    let before = hash(repo.path());
    write(outside.path(), "secret.txt", "changed");
    assert_eq!(before, hash(repo.path()));
    link(repo.path(), "src/missing", "../elsewhere.txt");
    repo.commit("re-point");
    assert_ne!(before, hash(repo.path()));
}

#[test]
fn a_link_loop_terminates() {
    for (path, target) in [
        // A link to its own directory, and to the project root.
        ("src/self", "."),
        ("src/up", ".."),
        // Two links pointing at each other, which never resolve.
        ("src/a", "b"),
    ] {
        let repo = FixtureRepo::new();
        tree(repo.path());
        link(repo.path(), path, target);
        if path == "src/a" {
            link(repo.path(), "src/b", "a");
        }
        repo.commit("loop");
        let first = hash(repo.path());
        assert_eq!(first, hash(repo.path()), "{path}");
    }
}
