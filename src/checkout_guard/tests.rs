use super::*;
use std::collections::BTreeMap;

/// A repository with two commits; returns it and the first and second commits. Git runs through
/// [`crate::git::command`], which drops an inherited `GIT_DIR` or `GIT_INDEX_FILE`: inside a
/// commit hook they'd point these commands at the repository being committed to.
fn repo() -> (tempfile::TempDir, String, String) {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let status = crate::git::command(dir.path()).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "test@example.com"]);
    run(&["config", "user.name", "test"]);
    std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
    run(&["add", "a.txt"]);
    run(&["commit", "-q", "-m", "one"]);
    let first = git(dir.path(), &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    std::fs::write(dir.path().join("a.txt"), "two\n").unwrap();
    run(&["commit", "-q", "-am", "two"]);
    let second = git(dir.path(), &["rev-parse", "HEAD"])
        .unwrap()
        .trim()
        .to_string();
    (dir, first, second)
}

fn on_actions(sha: &str) -> impl Fn(&str) -> Option<String> {
    let env: BTreeMap<&str, String> = [
        ("GITHUB_ACTIONS", "true".to_string()),
        ("GITHUB_SHA", sha.to_string()),
    ]
    .into_iter()
    .collect();
    move |name| env.get(name).cloned()
}

#[test]
fn the_commit_under_test_checked_out_clean_passes() {
    let (dir, _, second) = repo();
    // A file the job adds (cigen's caches, a tool it installs) isn't the checkout's doing.
    std::fs::write(dir.path().join("untracked.txt"), "x\n").unwrap();
    assert_eq!(problem_with(dir.path(), on_actions(&second)), None);
}

#[test]
fn another_commit_is_a_problem() {
    let (dir, first, _) = repo();
    let problem = problem_with(dir.path(), on_actions(&first)).unwrap();
    assert!(
        problem.contains(&format!("not {first} (`GITHUB_SHA`)")),
        "{problem}"
    );
}

#[test]
fn a_changed_or_missing_tracked_file_is_a_problem() {
    let (dir, _, second) = repo();
    std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
    let problem = problem_with(dir.path(), on_actions(&second)).unwrap();
    assert!(problem.contains("1 tracked file(s) differ"), "{problem}");
    assert!(problem.contains("a.txt"), "{problem}");

    std::fs::remove_file(dir.path().join("a.txt")).unwrap();
    assert!(problem_with(dir.path(), on_actions(&second)).is_some());
}

#[test]
fn off_github_actions_nothing_is_checked() {
    let (dir, first, _) = repo();
    let env = |name: &str| (name == "GITHUB_SHA").then(|| first.clone());
    assert_eq!(problem_with(dir.path(), env), None);
}

#[test]
fn on_github_actions_without_a_sha_or_a_repository_it_runs() {
    let (dir, _, _) = repo();
    let no_sha = |name: &str| (name == "GITHUB_ACTIONS").then(|| "true".to_string());
    assert!(
        problem_with(dir.path(), no_sha)
            .unwrap()
            .contains("`GITHUB_SHA` isn't set")
    );

    let not_a_repo = tempfile::tempdir().unwrap();
    let problem = problem_with(not_a_repo.path(), on_actions("abc")).unwrap();
    assert!(problem.contains("can't be checked"), "{problem}");
}

#[test]
fn the_message_says_whether_a_change_is_staged() {
    let (dir, _, second) = repo();
    std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
    let problem = problem_with(dir.path(), on_actions(&second)).unwrap();
    assert!(problem.contains("(first: ` M a.txt`)"), "{problem}");

    let status = crate::git::command(dir.path())
        .args(["add", "a.txt"])
        .status()
        .unwrap();
    assert!(status.success());
    let problem = problem_with(dir.path(), on_actions(&second)).unwrap();
    assert!(problem.contains("(first: `M  a.txt`)"), "{problem}");
}

/// A skip-worktree file a sparse checkout left off the disk can't differ from the commit, so it
/// passes; one still on disk could have been edited without `git status` seeing, so it doesn't.
#[test]
fn a_skip_worktree_file_passes_only_when_its_off_the_disk() {
    let (dir, _, second) = repo();
    let run = |args: &[&str]| {
        let status = crate::git::command(dir.path()).args(args).status().unwrap();
        assert!(status.success(), "git {args:?}");
    };
    run(&["update-index", "--skip-worktree", "a.txt"]);
    let on_disk = problem_with(dir.path(), on_actions(&second)).unwrap();
    assert!(on_disk.contains("not to look at"), "{on_disk}");
    std::fs::write(dir.path().join("a.txt"), "edited\n").unwrap();
    assert!(problem_with(dir.path(), on_actions(&second)).is_some());
    std::fs::remove_file(dir.path().join("a.txt")).unwrap();
    assert_eq!(problem_with(dir.path(), on_actions(&second)), None);
    // Assume-unchanged is still refused, on disk or not.
    run(&["update-index", "--no-skip-worktree", "a.txt"]);
    run(&["checkout", "--", "a.txt"]);
    run(&["update-index", "--assume-unchanged", "a.txt"]);
    assert!(problem_with(dir.path(), on_actions(&second)).is_some());
}
