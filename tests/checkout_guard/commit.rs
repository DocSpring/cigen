//! `cigen hash` on GitHub Actions in a repository with two commits: the checkout guard's
//! answers for the commit under test, another commit, and tracked files that differ from it,
//! including ones git is told not to look at.

use crate::support;
use crate::support::fixture_repo::FixtureRepo;

/// A fixture with two commits, checked out at the second: (repo, first, second).
fn two_commits() -> (FixtureRepo, String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      build:\n        \
         inputs: ['src/**']\n        steps:\n          - run: sh src/build.sh\n",
    )
    .write("src/build.sh", "echo one\n");
    let first = repo.commit("one");
    repo.write("src/build.sh", "echo two\n");
    let second = repo.commit("two");
    (repo, first, second)
}

/// `cigen hash --job build` as a GitHub job runs it (`sha` as `GITHUB_SHA`, or off GitHub
/// Actions): its hash and everything it printed.
fn hash(repo: &FixtureRepo, sha: Option<&str>) -> (String, String) {
    hash_with(repo, sha, &[])
}

/// [`hash`], with `env` set too.
fn hash_with(repo: &FixtureRepo, sha: Option<&str>, env: &[(&str, &str)]) -> (String, String) {
    let mut command = support::cigen();
    command
        .current_dir(repo.path())
        .args(["hash", "--job", "build"])
        .envs(env.iter().copied());
    if let Some(sha) = sha {
        command.env("GITHUB_ACTIONS", "true").env("GITHUB_SHA", sha);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8(output.stdout).unwrap();
    let printed = stdout.clone() + &String::from_utf8(output.stderr).unwrap();
    (stdout.lines().last().unwrap().to_string(), printed)
}

#[test]
fn the_commit_under_test_hashes_as_it_does_anywhere_else() {
    let (repo, _, second) = two_commits();
    let (local, _) = hash(&repo, None);
    let (on_actions, printed) = hash(&repo, Some(&second));
    assert_eq!(on_actions, local, "{printed}");
    assert!(!printed.contains("warning"), "{printed}");
}

#[test]
fn another_commit_checked_out_hashes_a_value_used_once() {
    let (repo, first, second) = two_commits();
    let (once, printed) = hash(&repo, Some(&first));
    assert!(
        printed.contains(&format!("the checkout left commit {second}, not {first}")),
        "{printed}"
    );
    let (again, _) = hash(&repo, Some(&first));
    assert_ne!(once, again, "each run's hash is its own");
    assert_ne!(once, hash(&repo, None).0);
}

#[test]
fn a_changed_tracked_file_hashes_a_value_used_once() {
    let (repo, _, second) = two_commits();
    // The first commit's script, as a checkout that left the wrong files would.
    repo.write("src/build.sh", "echo one\n");
    let (once, printed) = hash(&repo, Some(&second));
    assert!(printed.contains("1 tracked file(s) differ"), "{printed}");
    assert_ne!(once, hash(&repo, Some(&second)).0);
}

#[test]
fn a_container_job_whose_checkout_another_user_owns_still_skips() {
    let (repo, _, second) = two_commits();
    let (local, _) = hash(&repo, None);
    // git's stand-in for a checkout owned by another user, as in a container job: plain `git`
    // refuses it as dubious ownership.
    let owner = [("GIT_TEST_ASSUME_DIFFERENT_OWNER", "1")];
    let (on_actions, printed) = hash_with(&repo, Some(&second), &owner);
    assert_eq!(on_actions, local, "{printed}");
    assert!(!printed.contains("warning"), "{printed}");
}

#[test]
fn an_inherited_git_dir_never_makes_the_guard_check_another_checkout() {
    let (repo, first, second) = two_commits();
    let other = tempfile::tempdir().unwrap();
    let clone = other.path().join("clone");
    // Through cigen's git command, which drops an inherited GIT_DIR: inside a commit hook, clone
    // would make the hook's repository the clone's.
    let status = cigen::git::command(other.path())
        .args(["clone", "-q"])
        .arg(repo.path())
        .arg(&clone)
        .status()
        .unwrap();
    assert!(status.success());
    // The workspace holds the first commit; the inherited variables point at a clone of the
    // second, which hashing never reads.
    repo.git_output(&["checkout", "-q", &first]);
    let git_dir = clone.join(".git");
    let env = [
        ("GIT_DIR", git_dir.to_str().unwrap()),
        ("GIT_WORK_TREE", clone.to_str().unwrap()),
    ];
    let (once, printed) = hash_with(&repo, Some(&second), &env);
    assert!(
        printed.contains(&format!("the checkout left commit {first}, not {second}")),
        "{printed}"
    );
    assert_ne!(once, hash_with(&repo, Some(&second), &env).0);
}

#[test]
fn a_tracked_file_git_is_told_not_to_look_at_hashes_a_value_used_once() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let (repo, _, second) = two_commits();
        repo.git_output(&["update-index", flag, "src/build.sh"]);
        // The first commit's script, which `git status` no longer sees.
        repo.write("src/build.sh", "echo one\n");
        let (once, printed) = hash(&repo, Some(&second));
        assert!(
            printed.contains("git is told not to look at") && printed.contains("src/build.sh"),
            "{flag}\n{printed}"
        );
        assert_ne!(once, hash(&repo, Some(&second)).0, "{flag}");
    }
}
