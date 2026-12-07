//! `cigen replay` loads every commit's config in one process and one worktree path. The #301
//! case check lists the project's files once per load, so each commit is checked against its
//! own tree, not the first commit's (#371's review).

mod support;

use support::fixture_repo::FixtureRepo;

fn config(input: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        inputs: ['{input}']\n        steps:\n          - run: ls\n"
    )
}

/// Each commit's subject, and whether its config loaded.
fn loaded(repo: &FixtureRepo) -> Vec<(String, bool)> {
    let report = support::replay::report(
        repo.path(),
        &["--last", "3", "--no-resolve", "--commits"],
        &[],
    );
    report["commits"]
        .as_array()
        .expect("commits")
        .iter()
        .map(|commit| {
            (
                commit["subject"].as_str().unwrap().to_string(),
                commit.get("config_error").is_none(),
            )
        })
        .collect()
}

/// Wrong at the first commit, fixed by renaming the directory at the second.
#[test]
fn a_commit_that_fixes_the_case_loads() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("Docs/**"))
        .write("docs/x.md", "x\n");
    repo.commit("wrong");
    repo.git_output(&["mv", "docs", "Docs"]);
    repo.commit("fixed");
    repo.write("Docs/x.md", "y\n");
    repo.commit("still fixed");
    let commits = loaded(&repo);
    assert!(
        commits
            .iter()
            .any(|(subject, ok)| subject == "wrong" && !ok),
        "{commits:?}"
    );
    for subject in ["fixed", "still fixed"] {
        assert!(
            commits.iter().any(|(s, ok)| s == subject && *ok),
            "{commits:?}"
        );
    }
}

/// Right at the first commit, wrong once the directory is renamed.
#[test]
fn a_commit_that_breaks_the_case_is_refused() {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config("Docs/**"))
        .write("Docs/x.md", "x\n");
    repo.commit("right");
    repo.git_output(&["mv", "Docs", "docs"]);
    repo.commit("renamed");
    repo.write("docs/x.md", "y\n");
    repo.commit("still renamed");
    let commits = loaded(&repo);
    assert!(
        commits
            .iter()
            .any(|(subject, ok)| subject == "right" && *ok),
        "{commits:?}"
    );
    for subject in ["renamed", "still renamed"] {
        assert!(
            commits.iter().any(|(s, ok)| s == subject && !ok),
            "{commits:?}"
        );
    }
}
