//! A `--cache` two checkouts share (the hash step's falls back to `/tmp` without
//! `RUNNER_TEMP`) keeps each checkout's digests apart: a file with the same path, size and mtime
//! but other content in the second checkout is hashed again, never given the first's digest,
//! which would be a false skip.

mod support;

use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: sh src/test.sh\n";

/// A checkout whose `src/test.sh` holds `script`, with a fixed mtime.
fn checkout(script: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/test.sh", script);
    repo.commit("initial");
    let file = std::fs::File::options()
        .write(true)
        .open(repo.path().join("src/test.sh"))
        .unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(1_767_225_600))
        .unwrap();
    repo
}

fn hash(repo: &FixtureRepo, cache: Option<&Path>) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "test"]);
    if let Some(cache) = cache {
        command.arg("--cache").arg(cache);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn a_shared_cache_never_gives_one_checkouts_digest_to_another() {
    let shared = tempfile::tempdir().unwrap();
    let cache = shared.path().join("cigen/file-hashes.json");
    // The same length, so only the content differs.
    let a = checkout("echo testing\n");
    let b = checkout("exit 1 #ting\n");
    let a_hash = hash(&a, Some(&cache));
    let b_hash = hash(&b, Some(&cache));
    assert_ne!(a_hash, b_hash, "b was given a's digest");
    assert_eq!(b_hash, hash(&b, None));
    // Each checkout still reads its own entries back.
    assert_eq!(a_hash, hash(&a, Some(&cache)));
}
