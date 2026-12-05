//! A job whose checkout keeps its hash from reading this commit's files (`cigen::checkout_options`)
//! never skips, in either mode: its `checkout:` or an `actions/checkout` step in its steps sets
//! `ref`, `sparse-checkout`, `submodules`, `path` and the like. `cigen explain` says so.

mod support;

use cigen_mockci::Outcome;
use serde_json::Value as Json;
use support::fixture_repo::FixtureRepo;
use support::planner::{fixture_with, run};
use support::skip::{TEST_STEP, push, simulator};

const MODES: [&str; 2] = ["planner", "in_job"];

/// The planner fixture with `test_extra` in `test`'s config, under `mode`.
fn fixture_in(mode: &str, test_extra: &str) -> (FixtureRepo, String) {
    let repo = fixture_with(test_extra, "");
    let config = std::fs::read_to_string(repo.path().join(".cigen/config.yml")).unwrap();
    let config = config.replace("skip: planner", &format!("skip: {mode}"));
    repo.write(".cigen/config.yml", &config).generate();
    (repo, config)
}

/// The review's case: a job checks out a fixed ref, and a later commit changes the job's step.
/// Its hash read the ref's files, not the commit's, so the new commit's run skipped a job that
/// now fails: under the planner, which checked out that ref too, and in the job's own skip flow.
/// A sparse checkout is the same: the hash missed `.cigen/`, which it leaves out. Such a job has
/// no skip flow and the planner leaves it out, so it runs (mockci's checkout honours `ref` and
/// `sparse-checkout`). The ref is a tag on the first commit; a branch such as `main` checked out
/// by a pull request's run is the same case.
#[test]
fn a_job_whose_checkout_moves_the_tree_runs_when_its_config_changes_in_both_modes() {
    for checkout in ["ref: stable", "sparse-checkout: tests"] {
        for mode in MODES {
            let (repo, config) =
                fixture_in(mode, &format!("        checkout:\n          {checkout}\n"));
            let mut sim = simulator(&repo);
            let sha = repo.commit("initial");
            repo.git_output(&["tag", "stable"]);
            let first = run(&mut sim, &push(&sha));
            assert_eq!(
                first.job("test").result,
                Outcome::Success,
                "{checkout} {mode}: {first}"
            );

            repo.write(
                ".cigen/config.yml",
                &config.replace("command: sh tests/test.sh", "command: exit 1"),
            )
            .generate();
            let sha = repo.commit("break the test job");
            let broken = run(&mut sim, &push(&sha));
            assert_eq!(
                broken.job("test").result,
                Outcome::Failure,
                "{checkout} {mode}: {broken}"
            );
        }
    }
}

/// An `actions/checkout` step in the job's own steps counts as its `checkout:` does: one with
/// `ref` checks out the ref's files, so the job must run when its config changes.
#[test]
fn a_checkout_step_with_a_ref_runs_the_job_when_its_config_changes_in_both_modes() {
    for mode in MODES {
        let (repo, config) = fixture_in(mode, "");
        let config = config.replace(
            "          - run: { name: Run tests, command: sh tests/test.sh }",
            "          - uses: actions/checkout@v4\n            with: { ref: stable }\n          \
             - run: { name: Run tests, command: sh tests/test.sh }",
        );
        assert!(config.contains("ref: stable"), "{config}");
        repo.write(".cigen/config.yml", &config).generate();
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        repo.git_output(&["tag", "stable"]);
        let first = run(&mut sim, &push(&sha));
        assert_eq!(
            first.job("test").result,
            Outcome::Success,
            "{mode}: {first}"
        );

        repo.write(
            ".cigen/config.yml",
            &config.replace("command: sh tests/test.sh", "command: exit 1"),
        )
        .generate();
        let sha = repo.commit("break the test job");
        let broken = run(&mut sim, &push(&sha));
        assert_eq!(
            broken.job("test").result,
            Outcome::Failure,
            "{mode}: {broken}"
        );
    }
}

/// `submodules: true` brings in a submodule's files, which the hash doesn't read: a commit that
/// only moves the submodule's pin (its gitlink) must run the job, in both modes.
#[test]
fn a_job_with_submodules_runs_when_only_a_submodules_pin_moves() {
    let pin = |repo: &FixtureRepo, sha: &str| {
        repo.git_output(&[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{sha},vendor/lib"),
        ]);
    };
    for mode in MODES {
        let (repo, _) = fixture_in(mode, "        checkout:\n          submodules: true\n");
        pin(&repo, "1111111111111111111111111111111111111111");
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial, with a submodule");
        let first = run(&mut sim, &push(&sha));
        assert!(first.job("test").ran(TEST_STEP), "{mode}: {first}");

        pin(&repo, "2222222222222222222222222222222222222222");
        let sha = repo.commit("move the submodule's pin");
        let moved = run(&mut sim, &push(&sha));
        assert!(moved.job("test").ran(TEST_STEP), "{mode}: {moved}");
    }
}

/// `cigen explain` says a job whose checkout moves the tree never skips, and why.
#[test]
fn explain_says_such_a_job_never_skips() {
    let (repo, _) = fixture_in("in_job", "        checkout:\n          path: app\n");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let explained: Json = serde_json::from_slice(&output.stdout).unwrap();
    let reason = explained["always_runs"].as_str().unwrap_or_default();
    assert!(reason.contains("`path`"), "{explained}");

    let output = support::cigen()
        .current_dir(repo.path())
        .args(["explain", "test"])
        .output()
        .unwrap();
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(
        text.contains("It never skips: its checkout sets `path`"),
        "{text}"
    );
}
