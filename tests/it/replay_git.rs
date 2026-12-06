//! `cigen replay` and the repository it replays: it hashes each old commit's own files even with
//! `GIT_DIR` set, runs none of the repository's hooks, and leaves no worktree registered, whether
//! it finishes, is stopped with SIGTERM, or was killed outright before.

use crate::support;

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

/// How many worktrees `git worktree list` shows while the replay may be adding one. `git worktree
/// add` creates `.git/worktrees/<name>/` before it writes `commondir` there, and a list in between
/// fails ("failed to read .git/worktrees/tree/commondir"), so a failed list counts as not added yet.
fn worktrees_while_adding(repo: &FixtureRepo) -> usize {
    cigen_mockci::git::run(&["worktree", "list", "--porcelain"], repo.path())
        .map(|out| {
            out.lines()
                .filter(|line| line.starts_with("worktree "))
                .count()
        })
        .unwrap_or(0)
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
    std::fs::write(
        &hook,
        format!("#!/bin/sh\ntouch '{}'\nexit 1\n", marker.display()),
    )
    .unwrap();
    make_executable(&hook);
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

#[cfg(unix)]
#[test]
fn sigterm_stops_the_replay_and_removes_its_worktree() {
    let repo = history(200);
    let child = std::process::Command::new(assert_cmd::cargo::cargo_bin("cigen"))
        .args(["replay", "--last", "200", "--format", "json"])
        .current_dir(repo.path())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // Wait until the replay has its worktree, then stop it.
    let started = std::time::Instant::now();
    while worktrees_while_adding(&repo) < 2 {
        assert!(
            started.elapsed().as_secs() < 30,
            "replay never added a worktree"
        );
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let pid = child.id().to_string();
    std::process::Command::new("kill")
        .args(["-TERM", &pid])
        .status()
        .unwrap();
    let output = child.wait_with_output().unwrap();
    // Run with --format json, so the error is JSON on stdout.
    let message = support::replay::error_message(&output);
    assert!(message.contains("interrupted"), "{message}");
    assert_eq!(worktrees(&repo).len(), 1, "{:?}", worktrees(&repo));
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(not(unix))]
fn make_executable(_: &std::path::Path) {}
