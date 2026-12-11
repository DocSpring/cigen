//! A job whose checkout goes to a subdirectory runs a local action through it (#693): under
//! `checkout: { path: src }`, `uses: ./src/.github/actions/up` is the project's
//! `.github/actions/up`. The inputs reader and the hash's walk read it there, as the artifact
//! check already did (#682).

mod support;

use support::fixture_repo::FixtureRepo;

/// A project whose job `other` checks out to `path` and then uses `uses`, a local action at
/// `.github/actions/up` with `runs` as its composite steps, then runs `after`.
fn project(path: &str, uses: &str, runs: &str, after: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      other:\n        image: rust:latest\n        \
             inputs: ['other/**']\n        checkout:\n          path: {path}\n        steps:\n          \
             - run: echo other\n          - uses: {uses}\n{after}"
        ),
    )
    .write(
        ".github/actions/up/action.yml",
        &format!("runs:\n  using: composite\n  steps:\n{runs}"),
    )
    .write("other/a.txt", "a\n");
    repo.commit("project");
    repo
}

fn cigen(repo: &FixtureRepo, args: &[&str]) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).to_string() + &String::from_utf8_lossy(&output.stderr)
}

const ECHO: &str = "    - run: echo logging in\n      shell: bash\n";

#[test]
fn a_local_action_through_the_checkout_path_is_the_projects() {
    for (path, uses) in [
        ("src", "./src/.github/actions/up"),
        ("./src/", "./src/.github/actions/up"),
        ("a/b", "./a/b/.github/actions/up"),
    ] {
        let repo = project(path, uses, ECHO, "");
        let explained = cigen(&repo, &["explain", "other"]);
        assert!(
            !explained.contains("isn't in the project"),
            "{path}: {explained}"
        );
        assert!(
            explained.contains(".github/actions/up/action.yml"),
            "{path}: {explained}"
        );
        let before = cigen(&repo, &["hash", "--job", "other"]);
        repo.write(
            ".github/actions/up/action.yml",
            &format!("runs:\n  using: composite\n  steps:\n{ECHO}    - run: echo two\n      shell: bash\n"),
        );
        repo.commit("change the action");
        assert_ne!(before, cigen(&repo, &["hash", "--job", "other"]), "{path}");
    }
}

/// The hash's walk reads the action there too: one that installs git hooks is followed by a
/// step that runs git, so the job is refused as when the action is used from the root.
#[test]
fn the_walk_reads_the_action_through_the_checkout_path() {
    let hooks = "    - run: pre-commit install\n      shell: bash\n";
    let after = "          - run: git diff --exit-code\n";
    let repo = project("src", "./src/.github/actions/up", hooks, after);
    let explained = cigen(&repo, &["explain", "other"]);
    assert!(explained.contains("may install git hooks"), "{explained}");
}
