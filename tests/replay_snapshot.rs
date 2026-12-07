//! Replay reuses git's listings within a commit (`pathspec::Snapshot`, #360), never across
//! commits: a listing carried over would hash a later commit with an earlier commit's files,
//! a false skip. Every commit's hashes here must equal a fresh `cigen hash` at that commit,
//! through files added, renamed, removed and changed in case between commits.

mod support;

use std::collections::BTreeMap;
use support::fixture_repo::FixtureRepo;
use support::replay::report;
use support::replay_history::{DAY, IMAGE, START};

/// `test` is a matrix job over `src/**` (each instance hashed with its entry), and `docs` hashes
/// `docs/**` less its drafts. A case check at hashing time is checked through a snapshot in
/// `pathspec/snapshot/tests.rs`: here, one would refuse the config when it loads, before replay
/// hashes anything.
fn config() -> String {
    format!(
        "provider: github
workflows:
  ci:
    jobs:
      test:
        {IMAGE}
        inputs: ['src/**']
        matrix:
          toolchain: [stable, beta]
        steps:
          - run: cargo test
      docs:
        {IMAGE}
        inputs: {{ include: ['docs/**'], exclude: ['docs/drafts/**'] }}
        steps:
          - run: make docs
"
    )
}

const ENTRIES: [(&str, &str); 2] = [
    ("test-stable", r#"{"toolchain":"stable"}"#),
    ("test-beta", r#"{"toolchain":"beta"}"#),
];

/// What `cigen hash` prints for each run at `sha`, checked out on its own.
fn fresh(repo: &FixtureRepo, sha: &str) -> BTreeMap<String, String> {
    repo.git_output(&["checkout", "-q", "--detach", sha]);
    let hash = |args: &[&str]| {
        let output = support::cigen()
            .current_dir(repo.path())
            .arg("hash")
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "cigen hash {args:?} at {sha}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap().trim().to_string()
    };
    let mut hashes: BTreeMap<String, String> = ENTRIES
        .iter()
        .map(|(name, entry)| {
            (
                name.to_string(),
                hash(&["--job", "test", "--matrix", entry]),
            )
        })
        .collect();
    hashes.insert("docs".into(), hash(&["--job", "docs"]));
    hashes
}

#[test]
fn every_commit_hashes_as_a_fresh_run_does() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config())
        .write("src/lib.rs", "lib")
        .write("docs/a.md", "a")
        .write("docs/drafts/x.md", "x")
        .write("README.md", "v1");
    let mut shas = vec![repo.commit_at("c1", START)];
    let mut step = |message: &str, change: &dyn Fn(&FixtureRepo)| {
        change(&repo);
        let n = shas.len() as i64;
        shas.push(repo.commit_at(message, START + n * DAY));
    };
    step("c2: a file added", &|repo| {
        repo.write("src/new.rs", "new");
    });
    step("c3: renamed", &|repo| {
        repo.git_output(&["mv", "src/new.rs", "src/renamed.rs"]);
    });
    step("c4: case changed", &|repo| {
        repo.git_output(&["mv", "docs/a.md", "docs/A.md"]);
    });
    step("c5: removed", &|repo| {
        repo.git_output(&["rm", "-q", "src/renamed.rs"]);
    });
    step("c6: an excluded draft added", &|repo| {
        repo.write("docs/drafts/y.md", "y");
    });
    let report = report(repo.path(), &["--last", "6"], &[]);
    let commits = report["commits"].as_array().unwrap();
    assert_eq!(commits.len(), shas.len());
    let mut replayed = Vec::new();
    for (commit, sha) in commits.iter().zip(&shas) {
        assert_eq!(commit["sha"], sha.as_str());
        let hashes: BTreeMap<String, String> = serde_json::from_value(commit["hashes"].clone())
            .unwrap_or_else(|_| panic!("no hashes: {commit:#}\n{report:#}"));
        assert_eq!(hashes, fresh(&repo, sha), "{}", commit["subject"]);
        replayed.push(hashes);
    }
    // Each change moved what it touched: a listing carried over from the commit before would
    // have hashed it as unchanged.
    for (n, job) in [(1, "test-stable"), (2, "test-beta"), (3, "docs")] {
        assert_ne!(replayed[n][job], replayed[n - 1][job], "c{} {job}", n + 1);
    }
    // Removing the file brings back c1's files, and an excluded draft changes nothing.
    assert_eq!(replayed[4]["test-stable"], replayed[0]["test-stable"]);
    assert_eq!(replayed[5]["docs"], replayed[4]["docs"]);
}
