//! #390: inside a local composite action, the action path is the action's own directory, so
//! `run: $GITHUB_ACTION_PATH/script.sh` (the commonest form, strapi's) hashes the script rather
//! than making the job always run. End to end in mockci: the job skips on an unrelated commit,
//! runs when the script it reaches changes, and stays skipped when another action's script does.

mod support;

use std::os::unix::fs::PermissionsExt;
use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// The job: the local action `./.github/actions/<used>`, then the test step.
fn job(used: &str) -> String {
    format!(
        "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: ./.github/actions/{used}\n  - name: Run tests\n    run: echo testing\n"
    )
}

/// strapi's `run-api-tests`: the script run as the command, with no `#!` line, and an input
/// handed to it through `env:`.
const STRAPI: &str = "inputs:\n  options:\n    description: Options\nruns:\n  using: composite\n  steps:\n    - run: $GITHUB_ACTION_PATH/script.sh\n      shell: bash\n      env:\n        OPTIONS: ${{ inputs.options }}\n";

/// A repository with the actions `files` (path under `.github/actions/`, text), the job using
/// `used`, generated and committed.
fn repo(used: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", &job(used))
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in files {
        write_action_file(&repo, path, text);
    }
    repo.generate();
    repo
}

/// Writes `.github/actions/<path>`; a script is executable, as a committed one run as the command
/// must be.
fn write_action_file(repo: &FixtureRepo, path: &str, text: &str) {
    let path = format!(".github/actions/{path}");
    repo.write(&path, text);
    if path.ends_with(".sh") {
        let full = repo.path().join(&path);
        std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// Runs the workflow on a new commit after `change` and says whether the test step ran.
fn ran_after(
    repo: &FixtureRepo,
    sim: &mut cigen_mockci::Simulator,
    change: &dyn Fn(&FixtureRepo),
) -> bool {
    change(repo);
    let sha = repo.commit("change");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    tests_ran(&run)
}

/// The three checks #390 asks for, with `script` the file whose edit must make the job run and
/// `other` a script of another action that must not.
fn skips_and_reruns(repo: &FixtureRepo, script: &str, other: &str) {
    let mut sim = simulator(repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run), "the first run runs: {run}");
    assert!(
        run.to_string().contains("reached"),
        "the action's script ran: {run}"
    );
    assert!(
        !ran_after(repo, &mut sim, &|repo| {
            repo.write("README.md", "unrelated\n");
        }),
        "an unrelated commit must skip"
    );
    assert!(
        !ran_after(repo, &mut sim, &|repo| {
            write_action_file(repo, other, "echo another action\n");
        }),
        "a script of another action must leave the job skipped"
    );
    assert!(
        ran_after(repo, &mut sim, &|repo| {
            write_action_file(repo, script, "echo reached again\n");
        }),
        "a change to the script the action runs must make the job run"
    );
}

#[test]
fn the_action_path_runs_the_actions_own_script() {
    let repo = repo(
        "run-api-tests",
        &[
            ("run-api-tests/action.yml", STRAPI),
            ("run-api-tests/script.sh", "echo reached \"$OPTIONS\"\n"),
            ("run-e2e-tests/action.yml", STRAPI),
            ("run-e2e-tests/script.sh", "echo e2e\n"),
        ],
    );
    skips_and_reruns(&repo, "run-api-tests/script.sh", "run-e2e-tests/script.sh");
}

/// A composite action using another: the nested one's action path is its own directory.
#[test]
fn a_nested_action_has_its_own_action_path() {
    let outer = "runs:\n  using: composite\n  steps:\n    - uses: ./.github/actions/inner\n";
    let inner = "runs:\n  using: composite\n  steps:\n    - run: $GITHUB_ACTION_PATH/run.sh\n      shell: bash\n";
    let repo = repo(
        "outer",
        &[
            ("outer/action.yml", outer),
            ("outer/run.sh", "echo outer, never run\n"),
            ("inner/action.yml", inner),
            ("inner/run.sh", "echo reached\n"),
            ("other/action.yml", inner),
            ("other/run.sh", "echo other\n"),
        ],
    );
    skips_and_reruns(&repo, "inner/run.sh", "other/run.sh");
}

/// A `cd` to the action path isn't placed (round 2 of the review of #419), so the job runs on
/// every commit, an unrelated one included.
#[test]
fn a_cd_to_the_action_path_always_runs() {
    let action = "runs:\n  using: composite\n  steps:\n    - run: cd \"$GITHUB_ACTION_PATH\" && sh ../shared/s.sh\n      shell: bash\n";
    let repo = repo(
        "check",
        &[
            ("check/action.yml", action),
            ("shared/s.sh", "echo reached\n"),
        ],
    );
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    assert!(tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));
    assert!(
        ran_after(&repo, &mut sim, &|repo| {
            repo.write("README.md", "unrelated\n");
        }),
        "a cd to the action path must make the job run every time"
    );
}
