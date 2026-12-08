//! `cigen::tree`: a tracked file is there and its text comes from disk; an untracked file git
//! doesn't ignore counts as the disk has it; an ignored file is never there. Outside git the
//! disk answers.

mod support;

use cigen::tree::{self, Entry};
use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".gitignore", "build/\nlocal.lock\n")
        .write("Cargo.toml", "[package]\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("deleted.txt", "gone\n");
    repo.commit("initial");
    std::fs::remove_file(repo.path().join("deleted.txt")).unwrap();
    repo.write("untracked.txt", "local\n")
        .write("local.lock", "ignored\n")
        .write("build/out.txt", "output\n")
        .write("scratch/notes.txt", "untracked dir\n");
    repo
}

fn p(path: &str) -> &Path {
    Path::new(path)
}

#[test]
fn tracked_and_unignored_files_exist_ignored_ones_dont() {
    let repo = repo();
    let base = repo.path();
    assert!(tree::is_file(base, p("Cargo.toml")).unwrap());
    assert!(tree::is_dir(base, p("src")).unwrap());
    assert!(tree::is_dir(base, p("src/")).unwrap());
    assert!(!tree::is_file(base, p("src")).unwrap());
    for ignored in ["local.lock", "build/out.txt"] {
        assert!(!tree::exists(base, p(ignored)).unwrap(), "{ignored}");
        assert_eq!(tree::read_to_string(base, p(ignored)).unwrap(), None);
    }
    assert!(!tree::is_dir(base, p("build")).unwrap());
    // Untracked but not ignored: a file about to be committed, as the disk has it.
    assert_eq!(
        tree::read_to_string(base, p("untracked.txt"))
            .unwrap()
            .as_deref(),
        Some("local\n")
    );
    assert!(tree::is_file(base, p("scratch/notes.txt")).unwrap());
    assert!(tree::is_dir(base, p("scratch")).unwrap());
    assert!(!tree::exists(base, p("nothing.txt")).unwrap());
    // A tracked file deleted from disk isn't there, as before.
    assert!(!tree::is_file(base, p("deleted.txt")).unwrap());
    assert_eq!(
        tree::read_to_string(base, p("Cargo.toml"))
            .unwrap()
            .as_deref(),
        Some("[package]\n")
    );
    assert_eq!(
        tree::read_to_string(base, p("./src/lib.rs"))
            .unwrap()
            .as_deref(),
        Some("pub fn one() {}\n")
    );
}

#[test]
fn a_subdirectory_asks_relative_to_itself() {
    let repo = repo();
    let src = repo.path().join("src");
    assert!(tree::is_file(&src, p("lib.rs")).unwrap());
    assert!(tree::is_file(&src, p("../Cargo.toml")).unwrap());
    assert!(!tree::is_file(&src, p("../local.lock")).unwrap());
    assert_eq!(
        tree::entry(&src, p("lib.rs")).unwrap(),
        Entry::File {
            skip_worktree: false
        }
    );
}

#[test]
fn an_edit_nobody_staged_is_read_from_disk() {
    let repo = repo();
    repo.write("Cargo.toml", "[package]\nname = \"edited\"\n");
    assert_eq!(
        tree::read_to_string(repo.path(), p("Cargo.toml"))
            .unwrap()
            .as_deref(),
        Some("[package]\nname = \"edited\"\n")
    );
}

/// A file a sparse checkout left off the disk (skip-worktree) is read from git, as the commit has
/// it: never "not there".
#[test]
fn a_file_a_sparse_checkout_left_out_is_read_from_git() {
    let repo = repo();
    repo.git_output(&["update-index", "--skip-worktree", "Cargo.toml"]);
    std::fs::remove_file(repo.path().join("Cargo.toml")).unwrap();
    assert_eq!(
        tree::read_to_string(repo.path(), p("Cargo.toml"))
            .unwrap()
            .as_deref(),
        Some("[package]\n")
    );
    assert!(tree::is_file(repo.path(), p("Cargo.toml")).unwrap());
}

#[test]
fn before_the_first_commit_the_disk_answers() {
    let repo = FixtureRepo::new();
    repo.write("package.json", "{}\n");
    assert!(tree::is_file(repo.path(), p("package.json")).unwrap());
}

#[test]
fn outside_git_the_disk_answers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("src/lib.rs"), "x\n").unwrap();
    assert_eq!(
        tree::entry(dir.path(), p("src/lib.rs")).unwrap(),
        Entry::Disk
    );
    assert!(tree::is_file(dir.path(), p("src/lib.rs")).unwrap());
    assert!(tree::is_dir(dir.path(), p("src")).unwrap());
    assert!(!tree::exists(dir.path(), p("nothing")).unwrap());
}

#[test]
fn a_path_outside_the_work_tree_is_the_disks() {
    let outer = tempfile::tempdir().unwrap();
    let repo = repo();
    let outside = outer.path().join("x.txt");
    std::fs::write(&outside, "x\n").unwrap();
    assert_eq!(tree::entry(repo.path(), &outside).unwrap(), Entry::Disk);
    assert!(tree::is_file(repo.path(), &outside).unwrap());
}

/// A tracked file deleted from disk (not yet staged) isn't among a directory's files, as hashing
/// leaves it out (review S2); one a sparse checkout left out is.
#[test]
fn files_under_leaves_out_a_deleted_tracked_file() {
    let repo = repo();
    repo.write("src/two.rs", "two\n");
    repo.commit("two");
    std::fs::remove_file(repo.path().join("src/two.rs")).unwrap();
    assert_eq!(
        tree::files_under(repo.path(), p("src")).unwrap(),
        [std::path::PathBuf::from("src/lib.rs")]
    );
    // A sparse checkout's file is in CI's checkout: listed, and read from git.
    repo.git_output(&["update-index", "--skip-worktree", "src/lib.rs"]);
    std::fs::remove_file(repo.path().join("src/lib.rs")).unwrap();
    assert_eq!(
        tree::files_under(repo.path(), p("src")).unwrap(),
        [std::path::PathBuf::from("src/lib.rs")]
    );
}
