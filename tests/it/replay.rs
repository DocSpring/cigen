//! `cigen replay` estimates skipping from git history. Each test builds a history with known
//! changes and dates, and checks the exact counts.

use crate::support;

use serde_json::Value;
use std::path::Path;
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
      docs:
        image: ubuntu-latest
        inputs: ['docs/**']
        steps:
          - run: npm run docs
      audit:
        image: ubuntu-latest
        steps:
          - run: cargo audit
"#;

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// Eight commits on main. Comments say what each one should do to `test` and `docs`
/// (`audit` has no inputs, so it always runs).
fn history() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "v1")
        .write("docs/index.md", "v1")
        .write("Cargo.lock", "lock v1")
        .write("README.md", "hello");
    repo.commit_at("c1: everything runs", START);
    repo.write("README.md", "hello again");
    repo.commit_at("c2: outside every input: both skip", START + DAY);
    repo.write("src/lib.rs", "v2");
    repo.commit_at("c3: src changed: test runs, docs skips", START + 2 * DAY);
    repo.write("Cargo.lock", "lock v2");
    repo.commit_at(
        "c4: the lockfile is a derived input: both run",
        START + 3 * DAY,
    );
    repo.write("docs/index.md", "v2");
    repo.commit_at("c5: docs changed: docs runs, test skips", START + 4 * DAY);
    repo.write("docs/index.md", "v1");
    repo.commit_at("c6: docs reverted to c4's: both skip", START + 5 * DAY);
    repo.write(
        "cigen.yml",
        &CONFIG.replace("cargo test --locked", "cargo test --locked --all"),
    );
    repo.commit_at(
        "c7: test's definition changed: test runs, docs skips",
        START + 6 * DAY,
    );
    repo.write("README.md", "two weeks later");
    repo.commit_at(
        "c8: 14 days idle: both markers expired, both run",
        START + 20 * DAY,
    );
    repo
}

fn replay(repo: &Path, args: &[&str]) -> Value {
    let output = support::cigen()
        .arg("replay")
        .args(args)
        .args(["--format", "json"])
        .current_dir(repo)
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "cigen replay failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("replay prints JSON")
}

fn counts(report: &Value, job: &str) -> (u64, u64) {
    let job = &report["jobs"][job];
    (
        job["ran"].as_u64().expect("ran"),
        job["skipped"].as_u64().expect("skipped"),
    )
}

#[test]
fn counts_what_each_commit_would_have_run_and_skipped() {
    let repo = history();
    let report = replay(repo.path(), &["--last", "8"]);

    assert_eq!(report["estimate"], true);
    assert_eq!(report["model"]["assume_pass"], true);
    assert_eq!(report["model"]["expiry_days"], 7);
    assert_eq!(report["range"]["commits"], 8);

    assert_eq!(counts(&report, "test"), (5, 3));
    assert_eq!(counts(&report, "docs"), (4, 4));
    assert_eq!(counts(&report, "audit"), (8, 0));
    assert_eq!(report["jobs"]["audit"]["always_runs"], true);

    assert_eq!(report["totals"]["job_runs"], 24);
    assert_eq!(report["totals"]["ran"], 17);
    assert_eq!(report["totals"]["skipped"], 7);

    let commits = report["commits"].as_array().expect("commits");
    let skipped = |i: usize| commits[i]["skipped"].clone();
    assert_eq!(skipped(1), serde_json::json!(["docs", "test"]), "c2");
    assert_eq!(
        skipped(3),
        serde_json::json!([]),
        "c4: the lockfile changed"
    );
    assert_eq!(
        skipped(5),
        serde_json::json!(["docs", "test"]),
        "c6: reverted"
    );
    assert_eq!(skipped(7), serde_json::json!([]), "c8: expired");
    assert!(commits[0]["subject"].as_str().unwrap().starts_with("c1:"));
}

#[test]
fn without_expiry_old_passes_still_count() {
    let repo = history();
    let report = replay(repo.path(), &["--last", "8", "--no-expiry"]);
    assert_eq!(report["model"]["expiry_days"], Value::Null);
    assert_eq!(counts(&report, "test"), (4, 4));
    assert_eq!(counts(&report, "docs"), (3, 5));
    assert_eq!(report["totals"]["skipped"], 9);
}

#[test]
fn a_hit_keeps_a_pass_alive() {
    // docs ran at day 0 and was skipped (a hit) every 5 days: each hit resets the 7-day clock.
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG)
        .write("src/lib.rs", "v1")
        .write("docs/index.md", "v1");
    repo.commit_at("docs runs", START);
    for i in 1..=4 {
        repo.write("src/lib.rs", &format!("v{}", i + 1));
        repo.commit_at("src only", START + i * 5 * DAY);
    }
    let report = replay(repo.path(), &["--last", "5"]);
    assert_eq!(counts(&report, "docs"), (1, 4));
}

#[test]
fn a_range_replays_first_parent_history_only() {
    let repo = history();
    let first = repo.rev("HEAD~5");
    repo.switch("side", true);
    repo.write("src/lib.rs", "side work");
    repo.commit_at("side branch", START + 21 * DAY);
    repo.switch("main", false);
    repo.merge("side", START + 22 * DAY);

    let range = format!("{first}..HEAD");
    let report = replay(repo.path(), &[range.as_str()]);
    // c4 to c8 and the merge: the side branch's own commit isn't replayed.
    assert_eq!(report["range"]["commits"], 6);
    let subjects: Vec<&str> = report["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["subject"].as_str().unwrap())
        .collect();
    assert!(!subjects.contains(&"side branch"), "{subjects:?}");
}

#[test]
fn a_config_from_outside_the_history_applies_to_every_commit() {
    // The case-study mode: the project's history has no cigen config.
    let repo = FixtureRepo::new();
    repo.write("src/lib.rs", "v1").write("docs/index.md", "v1");
    repo.commit_at("first", START);
    repo.write("README.md", "readme");
    repo.commit_at("readme", START + DAY);
    repo.write("src/lib.rs", "v2");
    repo.commit_at("src", START + 2 * DAY);

    let configs = tempfile::tempdir().unwrap();
    let config = configs.path().join("cigen.yml");
    std::fs::write(&config, CONFIG).unwrap();

    let report = replay(
        repo.path(),
        &["--last", "3", "--config", config.to_str().unwrap()],
    );
    assert_eq!(counts(&report, "test"), (2, 1));
    assert_eq!(counts(&report, "docs"), (1, 2));

    let own = replay(repo.path(), &["--last", "3"]);
    assert_eq!(own["totals"]["job_runs"], 0);
    assert_eq!(own["commits"][0]["no_config"], true);
}

#[test]
fn durations_estimate_minutes_saved() {
    let repo = history();
    let durations = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(durations.path(), r#"{"test": 10, "docs": 2}"#).unwrap();
    let report = replay(
        repo.path(),
        &[
            "--last",
            "8",
            "--durations",
            durations.path().to_str().unwrap(),
        ],
    );
    // test: 3 skips of 10 minutes; docs: 4 skips of 2. audit has no duration.
    assert_eq!(report["totals"]["minutes_saved"], 38.0);
    assert_eq!(report["totals"]["minutes_total"], 96.0);
    assert_eq!(
        report["totals"]["minutes_unknown"],
        serde_json::json!(["audit"])
    );
}

#[test]
fn text_output_says_it_is_an_estimate() {
    let repo = history();
    let output = support::cigen()
        .args(["replay", "--last", "8"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.contains("an estimate"), "{text}");
    assert!(text.contains("every run passed"), "{text}");
    assert!(text.contains("7 of 24 job runs"), "{text}");
}

#[test]
fn replay_leaves_no_worktree_behind() {
    let repo = history();
    replay(repo.path(), &["--last", "2"]);
    let worktrees = repo.git_output(&["worktree", "list"]);
    assert_eq!(worktrees.lines().count(), 1, "{worktrees}");
}

#[test]
fn workflow_picks_which_workflows_to_replay() {
    // Triggers aren't modelled, so a release workflow would count on every commit.
    let config = format!(
        "{CONFIG}  release:\n    jobs:\n      publish:\n        image: ubuntu-latest\n        steps:\n          - run: cargo publish\n"
    );
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config).write("src/lib.rs", "v1");
    repo.commit_at("first", START);
    repo.write("README.md", "readme");
    repo.commit_at("second", START + DAY);

    let all = replay(repo.path(), &["--last", "2"]);
    assert_eq!(counts(&all, "publish"), (2, 0));

    let ci = replay(repo.path(), &["--last", "2", "--workflow", "ci"]);
    assert!(ci["jobs"].get("publish").is_none(), "{}", ci["jobs"]);
    assert_eq!(ci["totals"]["job_runs"], 6);
    assert_eq!(ci["model"]["workflows"], serde_json::json!(["ci"]));
}
