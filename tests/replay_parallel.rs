//! `cigen replay` on GitHub hashes commits in parallel and decides them in order (#885). A long
//! history, longer than the workers may run ahead of the decisions, gets every commit's
//! decision right: a pass found at one commit is only there because an earlier one recorded it.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = r#"provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: cargo test --locked
"#;

const START: i64 = 1_767_225_600; // 2026-01-01
const COMMITS: usize = 150;

/// `src/lib.rs` at commit `index`: a new version every third commit, and back to an earlier
/// one every tenth.
fn version(index: usize) -> String {
    if index % 10 == 9 {
        format!("v{}", (index / 3) / 2)
    } else {
        format!("v{}", index / 3)
    }
}

#[test]
fn a_long_history_is_decided_in_commit_order() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG);
    for index in 0..COMMITS {
        repo.write("src/lib.rs", &version(index))
            .write("README.md", &format!("commit {index}"));
        repo.commit_at(&format!("commit {index}"), START + index as i64 * 600);
    }
    let output = support::cigen()
        .args(["replay", "--last", &COMMITS.to_string(), "--format", "json"])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let commits = report["commits"].as_array().unwrap();
    assert_eq!(commits.len(), COMMITS);
    // The job skips exactly when an earlier commit ran it with the same `src/`, all within a
    // pass's seven days.
    let mut seen = std::collections::BTreeSet::new();
    for (index, commit) in commits.iter().enumerate() {
        assert_eq!(commit["subject"], format!("commit {index}"));
        let skipped = !seen.insert(version(index));
        let expected = if skipped {
            serde_json::json!(["test"])
        } else {
            serde_json::json!([])
        };
        assert_eq!(commit["skipped"], expected, "commit {index}");
    }
}
