//! A git submodule under a job's input glob. `git ls-files` lists it as one entry, its gitlink,
//! and cigen hashes the commit it's pinned to: changing the pin reruns the job, and nothing
//! inside the submodule counts. It hashes the same checked out or not (CI with `submodules:
//! recursive`, or replay's worktrees, which don't check submodules out), or with its directory
//! gone. An input that reaches inside a submodule (`e2e/assets/**/*.c`, `**/*.c`) counts its pin
//! too, since git lists nothing inside it; so does a link to a directory holding one.

mod support;

use std::path::Path;
use support::fixture_repo::FixtureRepo;

fn config(input: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: [\"{input}\"]\n        steps:\n          - run: make e2e\n"
    )
}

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

/// A repository with `e2e/t.ts` and the submodule `e2e/assets` (holding `a.txt` and
/// `src/a.c`), hashing `input`, and the submodule's own repository, to add commits to.
fn with_submodule(input: &str) -> (FixtureRepo, FixtureRepo) {
    let sub = FixtureRepo::new();
    sub.write("a.txt", "a").write("src/a.c", "int a;");
    sub.commit("a");
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(input))
        .write("e2e/t.ts", "t");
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

/// Commits a change to the submodule and pins it.
fn pin_a_new_commit(repo: &FixtureRepo, sub: &FixtureRepo) {
    sub.write("a.txt", "b").write("src/a.c", "int b;");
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
}

#[test]
fn a_submodule_hashes_by_its_pinned_commit() {
    let (repo, sub) = with_submodule("e2e/**");
    let before = hash(repo.path());

    // A change inside the checked-out submodule that isn't pinned doesn't count.
    std::fs::write(repo.path().join("e2e/assets/a.txt"), "edited").unwrap();
    assert_eq!(hash(repo.path()), before);
    repo.git_output(&["-C", "e2e/assets", "checkout", "--quiet", "--", "a.txt"]);

    // Pinning a new commit reruns the job.
    pin_a_new_commit(&repo, &sub);
    assert_ne!(hash(repo.path()), before);
}

#[test]
fn an_input_inside_a_submodule_counts_its_pin() {
    for input in ["e2e/assets/**/*.c", "e2e/assets/src/a.c", "**/*.c"] {
        let (repo, sub) = with_submodule(input);
        let before = hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        assert_ne!(hash(repo.path()), before, "{input}");
    }
}

/// Unix only: a Windows checkout needs symlink rights to make the link.
#[cfg(unix)]
#[test]
fn a_link_to_a_directory_holding_a_submodule_counts_its_pin() {
    for target in ["e2e", "e2e/assets"] {
        let (repo, sub) = with_submodule("link");
        std::os::unix::fs::symlink(target, repo.path().join("link")).unwrap();
        repo.commit("link");
        let before = hash(repo.path());
        pin_a_new_commit(&repo, &sub);
        assert_ne!(hash(repo.path()), before, "{target}");
    }
}

#[test]
fn a_submodule_hashes_the_same_checked_out_or_not() {
    let (repo, _sub) = with_submodule("e2e/**");
    let checked_out = hash(repo.path());
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
    assert!(repo.path().join("e2e/assets").is_dir());
    assert_eq!(hash(repo.path()), checked_out);

    // Its directory gone altogether, git still knows the pin.
    std::fs::remove_dir(repo.path().join("e2e/assets")).unwrap();
    assert_eq!(hash(repo.path()), checked_out);
}
