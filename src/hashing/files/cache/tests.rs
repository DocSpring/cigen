use super::HashCache;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, SystemTime};

/// A cache at `dir/cache.json` holding `file`'s digest, saved.
fn cached(dir: &Path, file: &Path) -> Vec<u8> {
    let mut cache = HashCache::load(&dir.join("cache.json"), dir).unwrap();
    let metadata = fs::metadata(dir.join(file)).unwrap();
    let digest = super::super::content_digest(&dir.join(file)).unwrap();
    cache.store(file, &metadata, &digest);
    cache.save().unwrap();
    digest
}

fn lookup(dir: &Path, file: &Path) -> Option<Vec<u8>> {
    let cache = HashCache::load(&dir.join("cache.json"), dir).unwrap();
    let metadata = fs::metadata(dir.join(file)).unwrap();
    cache.lookup(file, &metadata).unwrap()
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

/// A file settled before the cache was written is trusted.
#[test]
fn a_file_older_than_the_cache_is_trusted() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    set_modified(
        &dir.path().join(file),
        SystemTime::now() - Duration::from_secs(60),
    );
    // Setting the mtime moved the ctime: the cache must be written in a later tick.
    next_tick();
    let digest = cached(dir.path(), file);
    assert_eq!(lookup(dir.path(), file), Some(digest));
}

/// Git's racy-clean rule (#394): an entry whose file isn't older than the cache file may have
/// changed in the same clock tick without its signature showing it, so it's hashed again.
#[test]
fn a_file_as_new_as_the_cache_is_hashed_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    cached(dir.path(), file);
    let modified = fs::metadata(dir.path().join(file))
        .unwrap()
        .modified()
        .unwrap();
    set_modified(&dir.path().join("cache.json"), modified);
    assert_eq!(lookup(dir.path(), file), None);
}

/// The issue's probe: a same-size change with the old mtime put back (as `touch -d` did, and as
/// a checkout in the same second gives) is never answered from the cache. The file is older than
/// the cache, so the racy rule doesn't apply; where there's a ctime, the write moved it.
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

/// The cache is written to a temporary file and renamed into place, so none is left behind.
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

/// A cache of another version is empty, even when its entries would otherwise be trusted.
#[test]
fn a_cache_of_another_version_is_empty() {
    let dir = tempfile::tempdir().unwrap();
    let file = Path::new("a.txt");
    fs::write(dir.path().join(file), "aaaa").unwrap();
    set_modified(
        &dir.path().join(file),
        SystemTime::now() - Duration::from_secs(60),
    );
    next_tick();
    let digest = cached(dir.path(), file);
    assert_eq!(
        lookup(dir.path(), file),
        Some(digest),
        "the entry is trusted"
    );
    let path = dir.path().join("cache.json");
    let text = fs::read_to_string(&path).unwrap();
    let version = format!("\"version\": {}", super::VERSION);
    assert!(text.contains(&version), "{text}");
    fs::write(&path, text.replace(&version, "\"version\": 1")).unwrap();
    assert_eq!(lookup(dir.path(), file), None);
}
