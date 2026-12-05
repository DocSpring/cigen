//! Repositories with a git submodule, for the tests that hash inputs reaching one.

use super::fixture_repo::FixtureRepo;
use std::path::Path;

pub fn config(input: &str) -> String {
    config_running(input, "make e2e")
}

pub fn config_running(input: &str, run: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      e2e:\n        image: ubuntu-latest\n        inputs: [\"{input}\"]\n        steps:\n          - run: {run}\n"
    )
}

pub fn hash(dir: &Path) -> String {
    let output = super::cigen()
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
pub fn with_submodule(input: &str) -> (FixtureRepo, FixtureRepo) {
    with_submodule_config(&config(input))
}

/// [`with_submodule`] with the whole config.
pub fn with_submodule_config(config: &str) -> (FixtureRepo, FixtureRepo) {
    let sub = FixtureRepo::new();
    sub.write("a.txt", "a").write("src/a.c", "int a;");
    sub.commit("a");
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config).write("e2e/t.ts", "t");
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
pub fn pin_a_new_commit(repo: &FixtureRepo, sub: &FixtureRepo) {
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

/// The hash is the same with the submodule deinitialised, and changes when a new commit is
/// pinned, checked out or not.
pub fn same_checked_out_or_not_and_changes_with_the_pin(
    repo: &FixtureRepo,
    sub: &FixtureRepo,
    case: &str,
) {
    let checked_out = hash(repo.path());
    deinit(repo);
    assert_eq!(hash(repo.path()), checked_out, "{case}: deinitialised");

    repo.git_output(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "update",
        "--init",
        "--quiet",
    ]);
    pin_a_new_commit(repo, sub);
    let pinned = hash(repo.path());
    assert_ne!(pinned, checked_out, "{case}: a new pin");
    deinit(repo);
    assert_eq!(
        hash(repo.path()),
        pinned,
        "{case}: a new pin, deinitialised"
    );
}

pub fn deinit(repo: &FixtureRepo) {
    repo.git_output(&["submodule", "deinit", "--quiet", "--force", "e2e/assets"]);
}
