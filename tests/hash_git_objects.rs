//! Fast defaults, PR 1: a file is hashed by its git object ID (the blob `git add` would store),
//! its mode and the attributes and config that decide its checkout's bytes. In CI, once the
//! checkout guard has proved the worktree matches the index and the index matches
//! `$GITHUB_SHA`, the IDs come from the index without reading a file; anywhere else they come
//! from the disk through `git hash-object`. Each test changes what a job reads and asserts the
//! hash moves, or pins what deliberately doesn't count.

mod support;

use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: cat src/a.txt\n";

fn run(repo: &FixtureRepo, ci: bool) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "t", "--base-dir", "."]);
    if ci {
        command
            .env("GITHUB_ACTIONS", "true")
            .env("GITHUB_SHA", repo.rev("HEAD"));
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The job's hash as a laptop (or CircleCI) computes it, from the disk.
fn hash(repo: &FixtureRepo) -> String {
    run(repo, false)
}

/// The job's hash on GitHub Actions at HEAD, with the checkout guard on.
fn hash_ci(repo: &FixtureRepo) -> String {
    run(repo, true)
}

/// A repository with `cigen.yml` and `src/a.txt` committed.
fn repo() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/a.txt", "aaaa\n");
    repo.commit("A");
    repo
}

#[cfg(unix)]
fn chmod(repo: &FixtureRepo, path: &str, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let path = repo.path().join(path);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
}

/// On a clean tree the index's IDs and the disk's are the same, so CI and a laptop agree.
#[test]
fn ci_and_a_laptop_agree_on_a_clean_tree() {
    let repo = repo();
    assert_eq!(hash(&repo), hash_ci(&repo));
}

/// An edit nobody staged is what the job reads: the hash is the disk's, not the index's.
#[test]
fn an_unstaged_edit_moves_the_hash() {
    let repo = repo();
    let before = hash(&repo);
    repo.write("src/a.txt", "bbbb\n");
    assert_ne!(before, hash(&repo));
}

/// In CI, a step that edits a tracked input before the hash step leaves the index's ID stale:
/// the guard sees the worktree differ from the index, and the hash is a value used once.
#[test]
fn in_ci_an_edit_before_the_hash_step_moves_the_hash() {
    let repo = repo();
    let before = hash_ci(&repo);
    repo.write("src/a.txt", "bbbb\n");
    assert_ne!(before, hash_ci(&repo));
}

/// In CI, an input git is told not to look at (`--assume-unchanged`) can be edited without
/// `git status` showing it: the index's ID mustn't be trusted for it.
#[test]
fn in_ci_an_assume_unchanged_edit_moves_the_hash() {
    let repo = repo();
    let before = hash_ci(&repo);
    repo.git_output(&["update-index", "--assume-unchanged", "src/a.txt"]);
    repo.write("src/a.txt", "bbbb\n");
    assert_ne!(before, hash_ci(&repo));
}

/// The same with `--skip-worktree`, which a sparse checkout sets: an edit on disk still counts.
#[test]
fn an_edit_to_a_skip_worktree_input_moves_the_hash() {
    let repo = repo();
    let before = hash(&repo);
    repo.git_output(&["update-index", "--skip-worktree", "src/a.txt"]);
    repo.write("src/a.txt", "bbbb\n");
    assert_ne!(before, hash(&repo));
    let before = hash_ci(&repo);
    repo.write("src/a.txt", "cccc\n");
    assert_ne!(before, hash_ci(&repo));
}

/// A sparse checkout leaves files off the disk; they're hashed by the index's IDs, as a full
/// checkout of the same commit hashes them.
#[test]
fn a_sparse_checkout_hashes_the_files_it_left_out() {
    // A step that names no file: one named in a step counts only when it's on disk.
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &CONFIG.replace("cat src/a.txt", "true"))
        .write("src/a.txt", "aaaa\n");
    repo.commit("A");
    repo.write("other/b.txt", "b\n");
    repo.commit("B");
    let full = hash(&repo);
    repo.git_output(&[
        "sparse-checkout",
        "set",
        "--no-cone",
        "/other/",
        "/cigen.yml",
    ]);
    assert!(!repo.path().join("src/a.txt").exists());
    assert_eq!(full, hash(&repo));
}

/// Making an input executable changes what the job can do with it.
#[cfg(unix)]
#[test]
fn making_an_input_executable_moves_the_hash() {
    let repo = repo();
    let before = hash(&repo);
    chmod(&repo, "src/a.txt", 0o755);
    let local = hash(&repo);
    assert_ne!(before, local);
    repo.commit("executable");
    assert_eq!(local, hash_ci(&repo), "CI reads the mode from the index");
}

/// `.gitattributes` `eol=crlf` leaves the blob as it was but checks the file out with CRLF:
/// the bytes the job reads changed, so the hash moves, in CI (from the index) as well.
#[test]
fn a_gitattributes_eol_change_moves_the_hash() {
    let repo = repo();
    let before = (hash(&repo), hash_ci(&repo));
    repo.write(".gitattributes", "*.txt text eol=crlf\n");
    repo.commit("crlf");
    std::fs::remove_file(repo.path().join("src/a.txt")).unwrap();
    repo.git_output(&["checkout", "--", "src/a.txt"]);
    let bytes = std::fs::read(repo.path().join("src/a.txt")).unwrap();
    assert_eq!(bytes, b"aaaa\r\n");
    assert_ne!(before.0, hash(&repo));
    assert_ne!(before.1, hash_ci(&repo));
}

/// A clean filter (as Git LFS's): what's hashed is the blob git stores, so the disk and the
/// index agree, and a change to the filter's own config, which changes the checkout's bytes,
/// moves the hash.
#[test]
fn a_clean_filters_config_moves_the_hash() {
    let repo = FixtureRepo::new();
    repo.git_output(&["config", "filter.up.clean", "tr a-z A-Z"]);
    repo.git_output(&["config", "filter.up.smudge", "cat"]);
    repo.write("cigen.yml", CONFIG)
        .write(".gitattributes", "*.txt filter=up\n")
        .write("src/a.txt", "aaaa\n");
    repo.commit("A");
    let stored = repo.git_output(&["cat-file", "-p", "HEAD:src/a.txt"]);
    assert_eq!(stored, "AAAA\n", "the filter ran");
    let before = hash(&repo);
    assert_eq!(before, hash_ci(&repo));
    repo.git_output(&["config", "filter.up.smudge", "tr A-Z a-z"]);
    assert_ne!(before, hash(&repo));
}

/// Only tracked files count, as before: an untracked file under an input glob doesn't.
#[test]
fn an_untracked_file_under_an_input_glob_doesnt_count() {
    let repo = repo();
    let before = hash(&repo);
    repo.write("src/new.txt", "new\n");
    assert_eq!(before, hash(&repo));
}

/// A tracked file counts even when `.gitignore` matches it.
#[test]
fn a_tracked_file_gitignore_matches_counts() {
    let repo = repo();
    repo.write(".gitignore", "src/ignored.txt\n")
        .write("src/ignored.txt", "one\n");
    repo.git_output(&["add", "--force", "src/ignored.txt"]);
    repo.commit("ignored");
    let before = hash(&repo);
    repo.write("src/ignored.txt", "two\n");
    assert_ne!(before, hash(&repo));
}

/// A symlink is hashed by where it points (and what it points at): retargeting it moves the hash.
#[cfg(unix)]
#[test]
fn retargeting_an_input_symlink_moves_the_hash() {
    let repo = repo();
    repo.write("src/b.txt", "bbbb\n");
    std::os::unix::fs::symlink("a.txt", repo.path().join("src/link")).unwrap();
    repo.commit("link");
    let before = (hash(&repo), hash_ci(&repo));
    std::fs::remove_file(repo.path().join("src/link")).unwrap();
    std::os::unix::fs::symlink("b.txt", repo.path().join("src/link")).unwrap();
    assert_ne!(before.0, hash(&repo));
    repo.commit("retarget");
    assert_ne!(before.1, hash_ci(&repo));
}

/// The `--cache` file keys a digest by the file's signature and what it was computed under: a
/// `.gitattributes` change leaves the file untouched, but must not be answered from the cache.
#[test]
fn a_cached_digest_isnt_reused_after_an_attribute_change() {
    let repo = repo();
    let cache = repo.path().join(".git/cigen-cache.json");
    let hash_cached = |repo: &FixtureRepo| {
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["hash", "--job", "t", "--base-dir", "."])
            .arg("--cache")
            .arg(&cache)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    // Settled, so the cache keeps the entry (`RACY_WINDOW_NS`).
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let before = hash_cached(&repo);
    assert_eq!(before, hash_cached(&repo));
    repo.write(".gitattributes", "*.txt text eol=crlf\n");
    assert_ne!(before, hash_cached(&repo));
}
