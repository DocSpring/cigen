//! #394: `cigen hash --cache` trusted a cached digest when the file's whole-second mtime and size
//! matched, so checking out a commit with a same-size change in the same second kept the old
//! hash, a false skip (19 of 20 runs in the issue's probe). Now the cache compares nanosecond
//! mtime, ctime and inode, and never keeps a file changed within a second of the run's start: a
//! change in the tick it was hashed in leaves its signature as it was (the review of #396 had
//! 13 of 20 stale that way, and 18 of 20 when a later save carried such an entry forward).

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

fn entries(cache: &std::path::Path) -> serde_json::Map<String, serde_json::Value> {
    let file: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(cache).unwrap()).unwrap();
    file["entries"].as_object().unwrap().clone()
}

/// The racy rule: a file changed within a second of the run isn't kept, as its signature can't
/// show a change in the same tick; once it has settled it is, and the next run answers it from
/// the cache. Without the rule the first run would keep it. The file's mtime is put in the
/// future rather than relying on the run starting within a second of the checkout, which a
/// loaded machine may not.
#[test]
fn a_file_changed_within_the_window_isnt_kept_until_it_settles() {
    let (repo, a, _) = commits();
    let cache = repo.path().join(".git/cigen-cache-settle.json");
    repo.git_output(&["checkout", "--quiet", &a]);
    let file = repo.path().join("src/a.txt");
    let set = |time| {
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(time)
            .unwrap();
    };
    set(std::time::SystemTime::now() + Duration::from_secs(60));
    let first = hash(&repo, &cache);
    let key = std::fs::canonicalize(&file)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert!(!entries(&cache).contains_key(&key), "a racy file was kept");

    // An old mtime, and a ctime (moved by setting it) a second old: settled.
    set(std::time::SystemTime::now() - Duration::from_secs(60));
    std::thread::sleep(Duration::from_millis(1100));
    assert_eq!(hash(&repo, &cache), first);
    assert!(
        entries(&cache).contains_key(&key),
        "a settled file wasn't kept"
    );
    assert_eq!(hash(&repo, &cache), first);
}
