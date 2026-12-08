//! A `--cache` file cigen can't use (garbage, the format before #394, another version, or cut
//! short) is an empty cache: the hash is the one without a cache, and `cigen hash` never fails.
//! A CI cache restored from an older cigen keeps working, and every file is hashed again.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      t:\n        \
                      image: ubuntu-latest\n        inputs: ['src/**']\n        steps:\n          \
                      - run: cat src/a.txt\n";

fn hash(repo: &FixtureRepo, cache: Option<&Path>) -> String {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "t", "--base-dir", "."]);
    if let Some(cache) = cache {
        command.arg("--cache").arg(cache);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn an_unusable_cache_hashes_as_no_cache() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/a.txt", "aaaa");
    repo.commit("initial");
    let file = std::fs::canonicalize(repo.path().join("src/a.txt")).unwrap();
    let file = file.to_string_lossy();
    // A digest no file has: an entry anyone trusted would change the hash.
    let wrong = "00".repeat(32);
    let saved = format!(
        "{{\"version\": 3, \"entries\": {{\"{file}\": {{\"size\": 4, \"modified_ns\": \"1\", \
         \"changed_ns\": \"1\", \"inode\": 1, \"salt\": \"\", \"hash\": \"{wrong}\"}}}}}}"
    );
    let cases = [
        ("garbage", "not json at all".to_string()),
        (
            "the old format",
            format!("{{\"{file}\": {{\"modified\": 1, \"size\": 4, \"hash\": \"{wrong}\"}}}}"),
        ),
        (
            "the version before object IDs",
            saved.replace("\"version\": 3", "\"version\": 2"),
        ),
        ("cut short", saved[..saved.len() / 2].to_string()),
        ("empty", String::new()),
    ];
    let expected = hash(&repo, None);
    for (what, contents) in cases {
        let cache = repo.path().join(".git/cigen-cache.json");
        std::fs::write(&cache, contents).unwrap();
        assert_eq!(hash(&repo, Some(&cache)), expected, "{what}");
        // It was replaced by a cache of the current version.
        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&cache).unwrap()).unwrap();
        assert_eq!(written["version"], 3, "{what}");
    }
}
