use super::{HashCache, RACY_WINDOW_NS};
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// The cache at `dir/cache.json`, with the racy window `window`.
fn load(dir: &Path, window: u128) -> HashCache {
    HashCache::load_with_window(&dir.join("cache.json"), dir, window).unwrap()
}

/// Hashes `file` into the cache at `dir/cache.json` (racy window 0: only a file changed after
/// the run started is racy) and saves it.
fn cached(dir: &Path, file: &Path) -> Vec<u8> {
    cached_with(dir, file, 0)
}

fn cached_with(dir: &Path, file: &Path, window: u128) -> Vec<u8> {
    let mut cache = load(dir, window);
    let metadata = fs::metadata(dir.join(file)).unwrap();
    let digest = super::super::content_digest(&dir.join(file)).unwrap();
    cache.store(file, &metadata, "", &digest);
    cache.save().unwrap();
    digest
}

fn lookup(dir: &Path, file: &Path) -> Option<Vec<u8>> {
    let cache = load(dir, 0);
    let metadata = fs::metadata(dir.join(file)).unwrap();
    cache.lookup(file, &metadata, "")
}

/// Longer than a filesystem timestamp's tick (Linux updates them every few milliseconds), so
/// what happens after it has a later mtime or ctime.
fn next_tick() {
    std::thread::sleep(Duration::from_millis(50));
}

fn set_modified(path: &Path, time: SystemTime) {
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_modified(time)
        .unwrap();
}

fn modified(path: &Path) -> SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

/// A file settled before the run started is kept, and trusted next time.
#[test]
fn a_settled_file_is_kept_and_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    next_tick();
    let digest = cached(dir.path(), file);
    assert_eq!(lookup(dir.path(), file), Some(digest));
}

/// Review of #396, MUST 2: a file changed after the run started may have changed in the tick
/// it was hashed in, with the same signature, so it isn't kept.
#[test]
fn a_file_newer_than_the_run_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    let mut cache = load(dir.path(), 0);
    next_tick();
    fs::write(dir.path().join(file), "aaaa").unwrap();
    let metadata = fs::metadata(dir.path().join(file)).unwrap();
    cache.store(file, &metadata, "", &[1, 2, 3]);
    // Saved a tick later, so the cache file is newer than the file and the load-side rule
    // (`an_entry_as_new_as_the_cache_is_dropped_not_carried_forward`) wouldn't drop it.
    next_tick();
    cache.save().unwrap();
    assert_eq!(lookup(dir.path(), file), None);
}

/// The real window is a second: a file written just before the run isn't kept either.
#[test]
fn a_file_within_the_window_of_the_run_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    next_tick();
    cached_with(dir.path(), file, RACY_WINDOW_NS);
    assert_eq!(lookup(dir.path(), file), None);
}

/// Review of #396, MUST 1: an entry as new as the cache file (written another way, or by a
/// cigen before this rule) is dropped at load, so a save that moves the cache file's mtime on
/// doesn't carry it forward as settled.
#[test]
fn an_entry_as_new_as_the_cache_is_dropped_not_carried_forward() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    let path = dir.path().join(file);
    fs::write(&path, "aaaa").unwrap();
    next_tick();
    cached(dir.path(), file);
    set_modified(&dir.path().join("cache.json"), modified(&path));
    // A run that looks nothing up, then saves.
    load(dir.path(), 0).save().unwrap();
    next_tick();
    assert_eq!(lookup(dir.path(), file), None);
}

/// The issue's probe: a same-size change with the old mtime put back (as `touch -d` did, and as
/// a checkout in the same second gives) is never answered from the cache: the write moved the
/// ctime.
#[cfg(unix)]
#[test]
fn a_same_size_change_with_the_old_mtime_is_hashed_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    let path = dir.path().join(file);
    fs::write(&path, "aaaa").unwrap();
    let old = SystemTime::now() - Duration::from_secs(60);
    set_modified(&path, old);
    next_tick();
    cached(dir.path(), file);
    next_tick();
    fs::write(&path, "bbbb").unwrap();
    set_modified(&path, old);
    assert_eq!(lookup(dir.path(), file), None);
}

/// A cache cut short (a run killed mid-write before the writes were atomic) or from an older
/// cigen is an empty one, never an error.
#[test]
fn an_unreadable_cache_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    for contents in [
        "{\"/x/a.txt\": {\"modified\": 1, \"size\": 4, \"hash\": \"ab",
        "{\"/x/a.txt\": {\"modified\": 1, \"size\": 4, \"hash\": \"ab\"}}",
    ] {
        fs::write(dir.path().join("cache.json"), contents).unwrap();
        assert_eq!(lookup(dir.path(), file), None, "{contents}");
    }
}

/// A cache of another version is empty, even when its entries would otherwise be trusted.
#[test]
fn a_cache_of_another_version_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    next_tick();
    let digest = cached(dir.path(), file);
    assert_eq!(
        lookup(dir.path(), file),
        Some(digest),
        "the entry is trusted"
    );
    let path = dir.path().join("cache.json");
    let text = fs::read_to_string(&path).unwrap();
    let version = format!("\"version\":{}", super::VERSION);
    assert!(text.contains(&version), "{text}");
    fs::write(&path, text.replace(&version, "\"version\":1")).unwrap();
    assert_eq!(lookup(dir.path(), file), None);
}

/// A digest that isn't hex is a miss, never an error that fails the run.
#[test]
fn a_digest_that_isnt_hex_is_a_miss() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    next_tick();
    let digest = cached(dir.path(), file);
    let path = dir.path().join("cache.json");
    let text = fs::read_to_string(&path).unwrap();
    let hex = hex::encode(&digest);
    assert!(text.contains(&hex), "{text}");
    fs::write(&path, text.replace(&hex, &"z".repeat(hex.len()))).unwrap();
    assert_eq!(lookup(dir.path(), file), None);
}

/// The cache is written to a temporary file and renamed into place, and the clock probe goes:
/// nothing is left behind.
#[test]
fn saving_leaves_only_the_cache() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    cached(dir.path(), file);
    let mut names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.txt", "cache.json"]);
}

/// A save that can't rename into place (here the cache's path is a directory) fails, and
/// removes its temporary file.
#[test]
fn a_failed_save_leaves_no_temporary_file() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("cache.json/inside")).unwrap();
    assert!(load(dir.path(), 0).save().is_err());
    let names: Vec<String> = fs::read_dir(dir.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["cache.json"]);
}

/// Review of #396, round 2: a writer that puts the mtime back (`rsync -t`, `tar`, `cp -p`,
/// `touch -d`) leaves an old mtime and a new ctime. The ctime keeps it racy, so it isn't kept.
#[cfg(unix)]
#[test]
fn an_old_mtime_with_a_new_ctime_is_not_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    let path = dir.path().join(file);
    fs::write(&path, "aaaa").unwrap();
    set_modified(&path, SystemTime::now() - Duration::from_secs(60));
    cached_with(dir.path(), file, RACY_WINDOW_NS);
    assert_eq!(lookup(dir.path(), file), None);
}

/// Review of #396, round 2: the cache's filesystem may run ahead of the checkout's (an NFS
/// home, a 9p or virtiofs checkout). The run's start is the earlier of the two clocks, so a
/// file the run's checkout just wrote still counts as racy.
#[test]
fn a_cache_clock_ahead_of_the_checkouts_doesnt_make_a_new_file_settled() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    let mut cache = HashCache::load_skewed(
        &dir.path().join("cache.json"),
        dir.path(),
        RACY_WINDOW_NS,
        2 * RACY_WINDOW_NS,
    )
    .unwrap();
    let metadata = fs::metadata(dir.path().join(file)).unwrap();
    cache.store(file, &metadata, "", &[1, 2, 3]);
    next_tick();
    cache.save().unwrap();
    assert_eq!(lookup(dir.path(), file), None);
}

/// A checkout's clock is read in its git directory, a worktree's through its `.git` file, so no
/// probe file appears among the checkout's own.
#[test]
fn the_checkouts_clock_is_read_in_its_git_directory() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(super::clock::checkout_clock_dir(dir.path()), dir.path());
    let worktree_git = dir.path().join("main/.git/worktrees/w");
    fs::create_dir_all(&worktree_git).unwrap();
    fs::create_dir_all(dir.path().join("w")).unwrap();
    fs::write(
        dir.path().join("w/.git"),
        "gitdir: ../main/.git/worktrees/w\n",
    )
    .unwrap();
    assert_eq!(
        super::clock::checkout_clock_dir(&dir.path().join("w")),
        dir.path().join("w/../main/.git/worktrees/w")
    );
    assert_eq!(
        super::clock::checkout_clock_dir(&dir.path().join("main")),
        dir.path().join("main/.git")
    );
}
