//! #394: `cigen hash --cache` trusted a cached digest when the file's whole-second mtime and size
//! matched, so checking out a commit with a same-size change in the same second kept the old
//! hash, a false skip (19 of 20 runs in the issue's probe). Now the cache compares nanosecond
//! mtime, ctime and inode, and hashes again any file not older than the cache file itself.

mod support;

use std::time::Duration;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: cat src/a.txt\n";

fn hash(repo: &FixtureRepo, cache: &std::path::Path) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "t", "--base-dir", "."])
        .arg("--cache")
        .arg(cache)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Commit A holds `aaaa` in `src/a.txt`, commit B `bbbb`.
fn commits() -> (FixtureRepo, String, String) {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/a.txt", "aaaa");
    let a = repo.commit("A");
    repo.write("src/a.txt", "bbbb");
    let b = repo.commit("B");
    (repo, a, b)
}

/// The issue's probe: check out A, hash, check out B, hash, all at once. Each round must give B
/// its own hash.
#[test]
fn a_same_size_change_checked_out_at_once_changes_the_hash() {
    let (repo, a, b) = commits();
    let cache = repo.path().join(".git/cigen-cache.json");
    for round in 0..10 {
        let _ = std::fs::remove_file(&cache);
        repo.git_output(&["checkout", "--quiet", &a]);
        let first = hash(&repo, &cache);
        repo.git_output(&["checkout", "--quiet", &b]);
        let second = hash(&repo, &cache);
        assert_ne!(first, second, "round {round}: B kept A's hash");
    }
}

/// The same, with B's file given A's mtime (as `touch -d` did in the issue, 5 of 5 false skips).
#[test]
fn a_same_size_change_with_the_old_mtime_changes_the_hash() {
    let (repo, a, b) = commits();
    let cache = repo.path().join(".git/cigen-cache-mtime.json");
    repo.git_output(&["checkout", "--quiet", &a]);
    let file = repo.path().join("src/a.txt");
    let modified = std::fs::metadata(&file).unwrap().modified().unwrap() - Duration::from_secs(60);
    let set = |time| {
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    };
    set(modified);
    let first = hash(&repo, &cache);
    repo.git_output(&["checkout", "--quiet", &b]);
    set(modified);
    assert_ne!(first, hash(&repo, &cache), "B kept A's hash");
}
