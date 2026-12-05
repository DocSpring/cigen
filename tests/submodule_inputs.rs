//! A git submodule under a job's input glob. `git ls-files` lists it as one entry, its gitlink,
//! and cigen hashes the commit it's pinned to: changing the pin reruns the job, and nothing
//! inside the submodule counts. It hashes the same checked out or not (CI with `submodules:
//! recursive`, or replay's worktrees, which don't check submodules out).

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: [\"e2e/**\"]\n        steps:\n          - run: make e2e\n";

fn hash(dir: &Path) -> String {
    let output = support::cigen()
        .args(["hash", "--job", "e2e"])
        .current_dir(dir)
        .output()
        .expect("run cigen hash");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

/// A repository with `e2e/t.ts` and the submodule `e2e/assets`, and the submodule's own
/// repository, to add commits to.
fn with_submodule() -> (FixtureRepo, FixtureRepo) {
    let sub = FixtureRepo::new();
    sub.write("a.txt", "a");
    sub.commit("a");
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", CONFIG).write("e2e/t.ts", "t");
    let url = sub.path().to_string_lossy().into_owned();
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
        &url,
        "e2e/assets",
    ]);
    repo.commit("init");
    (repo, sub)
}

#[test]
fn a_submodule_hashes_by_its_pinned_commit() {
    let (repo, sub) = with_submodule();
    let before = hash(repo.path());

    // A change inside the checked-out submodule that isn't pinned doesn't count.
    std::fs::write(repo.path().join("e2e/assets/a.txt"), "edited").unwrap();
    assert_eq!(hash(repo.path()), before);
    repo.git_output(&["-C", "e2e/assets", "checkout", "--quiet", "--", "a.txt"]);

    // Pinning a new commit reruns the job.
    sub.write("a.txt", "b");
    sub.commit("b");
    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--quiet",
        "--remote",
        "e2e/assets",
    ]);
    repo.commit("pin b");
    assert_ne!(hash(repo.path()), before);
}

#[test]
fn a_submodule_hashes_the_same_checked_out_or_not() {
    let (repo, _sub) = with_submodule();
    let checked_out = hash(repo.path());
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
    assert!(repo.path().join("e2e/assets").is_dir());
    assert_eq!(hash(repo.path()), checked_out);
}
