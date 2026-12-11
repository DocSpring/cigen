//! #626 final review, end to end: under `strict_inputs: false` a step that downloads, or runs
//! what a pipe hands a shell, is never set aside, even after a part of the step cigen can't
//! read (a here-doc, an `eval`). When what's served changes and nothing in the commit does, the
//! job runs again, as it does on main.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A here-doc, which the lexer can't split into tokens, so the step is read line by line.
const HERE_DOC: &str = "cat <<EOT > /tmp/note\n              hi\n              EOT";

/// A repository whose `test` job, set aside, runs `setup` (lines of a block scalar) and then
/// reads `~/.npmrc`, generated.
fn repo_with(setup: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             strict_inputs: false\n        steps:\n          - name: Set up\n            \
             run: |\n              {setup}\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "cat ~/.npmrc 2>/dev/null || true\n")
    .generate();
    repo
}

/// Runs `setup` (given the served file's URL) twice on one commit, changing what's served
/// between the runs: the second must run the tests too.
fn runs_again(served_name: &str, setup: impl Fn(&str) -> String) {
    let served = tempfile::tempdir().unwrap();
    let file = served.path().join(served_name);
    std::fs::write(&file, "echo one\n").unwrap();
    let url = format!("file://{}", file.display());
    let setup = setup(&url);
    let repo = repo_with(&setup);
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{setup}: {first}");
    std::fs::write(&file, "echo two\n").unwrap();
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(
        second.job("test").ran(TEST_STEP),
        "{setup}: what's served changed, so the job must run again\n{second}"
    );
}

#[test]
fn a_pipe_into_a_shell_after_a_here_doc_runs_again() {
    runs_again("install.sh", |url| {
        format!("{HERE_DOC}\n              curl -sSL {url} | sh")
    });
}

#[test]
fn a_download_outside_the_project_after_a_here_doc_runs_again() {
    runs_again("npmrc", |url| {
        format!("{HERE_DOC}\n              curl -sSLo ~/.npmrc {url}")
    });
}

#[test]
fn a_download_outside_the_project_after_an_eval_runs_again() {
    runs_again("npmrc", |url| {
        format!("eval \"$SETUP\"; curl -sSLo ~/.npmrc {url}")
    });
}
