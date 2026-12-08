//! `cigen replay` and the repository it replays: it hashes each old commit's own files even with
//! `GIT_DIR` set, runs none of the repository's hooks, and leaves no worktree registered, whether
//! it finishes, is stopped with SIGTERM, or was killed outright before.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};

const CONFIG: &str = "provider: github
workflows:
  ci:
    jobs:
      test:
        image: ubuntu-latest
        inputs: ['src/**']
        steps:
          - run: cargo test
";

/// `commits` commits: c1 adds `src/`, every other commit changes `src/` (so `test` runs) and
/// every odd one only the README (so it skips).
fn history(commits: usize) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/lib.rs", "v0");
    repo.commit("c1");
    for n in 2..=commits {
        if n % 2 == 0 {
            repo.write("src/lib.rs", &format!("v{n}"));
        } else {
            repo.write("README.md", &format!("v{n}"));
        }
        repo.commit(&format!("c{n}"));
    }
    repo
}

fn worktrees(repo: &FixtureRepo) -> Vec<String> {
    repo.git_output(&["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .map(str::to_string)
        .collect()
}

#[test]
fn git_dir_in_the_environment_doesnt_change_which_files_are_hashed() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("src/a.rs", "a");
    repo.commit("c1: runs");
    repo.write("src/b.rs", "b");
    repo.commit("c2: a new input file: runs");
    repo.write("README.md", "r");
    repo.commit("c3: skips");
    std::fs::remove_file(repo.path().join("src/b.rs")).unwrap();
    repo.commit("c4: back to c1's inputs: skips");
    let git_dir = repo.path().join(".git").display().to_string();
    let work_tree = repo.path().display().to_string();
    let env = [
        ("GIT_DIR", git_dir.as_str()),
        ("GIT_WORK_TREE", work_tree.as_str()),
    ];
    // Honouring GIT_DIR, git would list HEAD's files at every commit, with no `src/b.rs`, so c2
    // would skip too.
    assert_eq!(
        counts(&report(repo.path(), &["--last", "4"], &env), "test"),
        (2, 2)
    );
}

#[test]
fn the_repositorys_hooks_dont_run() {
    let repo = history(3);
    let marker = repo.path().join("hook-ran");
    let hook = repo.path().join(".git/hooks/post-checkout");
    cigen_mockci::write_executable(
        &hook,
        &format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    report(repo.path(), &["--last", "3"], &[]);
    assert!(!marker.exists(), "replay ran the post-checkout hook");
}

#[test]
fn a_worktree_left_by_a_killed_replay_is_removed() {
    let repo = history(2);
    let stale = tempfile::Builder::new()
        .prefix("cigen-replay-")
        .tempdir()
        .unwrap()
        .keep();
    let tree = stale.join("tree").display().to_string();
    // No process has id 2^22 + 1 on Linux or macOS (both cap pids below it).
    repo.git_output(&[
        "worktree",
        "add",
        "--detach",
        "--lock",
        "--reason",
        "cigen replay (pid 4194305)",
        &tree,
        "HEAD",
    ]);
    report(repo.path(), &["--last", "2"], &[]);
    assert_eq!(worktrees(&repo).len(), 1, "{:?}", worktrees(&repo));
    assert!(
        !stale.exists(),
        "the stale worktree's directory is still there"
    );
}

/// SIGTERM stops the replay at the next commit: it removes its worktree, still reports the
/// commits it finished (and has written each to `--records`), and exits 130, never as if the
/// replay were complete (#383).
#[cfg(unix)]
#[test]
fn sigterm_stops_the_replay_reports_what_it_finished_and_removes_its_worktree() {
    let repo = history(200);
    let records = repo.path().join("records.jsonl");
    let child = std::process::Command::new(assert_cmd::cargo::cargo_bin("cigen"))
        .args(["replay", "--last", "200", "--format", "json", "--records"])
        .arg(&records)
        .current_dir(repo.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Wait until the replay has finished a commit, then stop it.
    let started = std::time::Instant::now();
    while std::fs::read_to_string(&records).map_or(true, |text| text.is_empty()) {
        assert!(
            started.elapsed().as_secs() < 60,
            "replay never finished a commit"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let pid = child.id().to_string();
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(130), "{stderr}");
    assert!(stderr.contains("Interrupted after"), "{stderr}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let after = report["interrupted"]["after"].as_u64().unwrap();
    assert_eq!(report["interrupted"]["of"], 200);
    assert!((1..200).contains(&after), "{after}");
    assert_eq!(report["range"]["commits"], after);
    assert_eq!(report["commits"].as_array().unwrap().len() as u64, after);
    // Every commit it reports is in the records file, in order.
    let text = std::fs::read_to_string(&records).unwrap();
    let shas: Vec<String> = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap()["sha"].to_string())
        .collect();
    let reported: Vec<String> = report["commits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|commit| commit["sha"].to_string())
        .collect();
    assert_eq!(shas, reported);
    assert_eq!(worktrees(&repo).len(), 1, "{:?}", worktrees(&repo));
}
