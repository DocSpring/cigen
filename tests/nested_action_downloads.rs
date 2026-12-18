//! #647, end to end: a job downloads a script, and a local action that another local action uses
//! runs it (by name or through the folder). When only the download changes, the job must run
//! again, or cigen must refuse the step.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{TEST_STEP, WORKFLOW, push, simulator};

/// A repository whose `test` job downloads `url` to `dir/x.sh`, then uses `outer`, which uses
/// `inner`, which runs `inner_run`.
fn repo_with(url: &str, dir: &str, inner_run: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: in_job\n    jobs:\n      \
             test:\n        image: rust:latest\n        inputs: ['src/**', 'tools/**']\n        \
             steps:\n          - run: 'mkdir -p {dir} && curl -fsSL -o {dir}/x.sh {url}'\n            \
             trust_inputs: the download is pinned by the inputs\n          \
             - uses: ./.github/actions/outer\n          \
             - run: {{ name: Run tests, command: sh src/test.sh }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("tools/check.sh", "for f in \"$1\"/*.sh; do sh \"$f\"; done\n")
    .write(
        ".github/actions/outer/action.yml",
        "name: outer\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/inner\n",
    )
    .write(
        ".github/actions/inner/action.yml",
        &format!(
            "name: inner\nruns:\n  using: composite\n  steps:\n    - run: {inner_run}\n      \
             shell: bash\n"
        ),
    );
    repo
}

/// Whether the job ran its tests on a second run of the same commit, after the download's
/// content changed; `None` when cigen refused the config.
fn reran_after_the_download_changed(inner_run: &str) -> Option<bool> {
    let served = tempfile::tempdir().unwrap();
    let script = served.path().join("x.sh");
    std::fs::write(&script, "echo one\n").unwrap();
    let url = format!("file://{}", script.display());
    let dir = format!("/tmp/cigen-647-{}", std::process::id());
    let repo = repo_with(&url, &dir, &inner_run.replace("DIR", &dir));
    if let Err(error) = repo.try_generate() {
        assert!(support::says_refused(&error), "{inner_run}\n{error}");
        // The refusal points at the step in the inner action.
        assert!(
            error.contains("in `.github/actions/inner/action.yml`, step 1"),
            "{inner_run}\n{error}"
        );
        return None;
    }
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert!(first.job("test").ran(TEST_STEP), "{inner_run}\n{first}");
    std::fs::write(&script, "echo two\n").unwrap();
    let second = sim.run(WORKFLOW, &push(&sha)).unwrap();
    Some(second.job("test").ran(TEST_STEP))
}

#[test]
fn a_download_a_nested_local_action_runs_reruns_the_job_or_is_refused() {
    for inner_run in ["sh DIR/x.sh", "tools/check.sh DIR"] {
        let reran = reran_after_the_download_changed(inner_run);
        assert_ne!(
            reran,
            Some(false),
            "{inner_run}: only the download changed, so the job must run again"
        );
    }
}

/// The control: a nested action that never reads the download leaves the job skipping, so the
/// test above can tell a skip from a rerun.
#[test]
fn a_nested_action_that_ignores_the_download_skips() {
    assert_eq!(reran_after_the_download_changed("echo hello"), Some(false));
}
