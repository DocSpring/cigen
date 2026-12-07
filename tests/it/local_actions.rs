//! Actions a job uses from its own repository are inputs: `uses: ./path` and `uses: $/path`
//! (the workflow's repository at the running commit), what their action.yml names in turn, and a
//! `uses:` cigen can't place makes the job always run.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// `cigen hash --job test` in a repository holding `files`, with the job's steps `steps`.
fn job_hash(steps: &str, files: &[(&str, &str)]) -> String {
    let repo = FixtureRepo::new();
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        inputs: [\"src/**\"]\n        steps:\n{steps}"
    );
    repo.write("cigen.yml", &config)
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, contents) in files {
        repo.write(path, contents);
    }
    repo.commit("initial");
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

const COMPOSITE: &str = "runs:\n  using: composite\n  steps:\n    - run: sh \"$GITHUB_ACTION_PATH/run.sh\"\n      shell: sh\n";

#[test]
fn a_self_repository_action_is_an_input() {
    let hash = |script: &str| {
        job_hash(
            "          - uses: $/.github/actions/check\n",
            &[
                (".github/actions/check/action.yml", COMPOSITE),
                (".github/actions/check/run.sh", script),
            ],
        )
    };
    assert_eq!(hash("echo one\n"), hash("echo one\n"));
    assert_ne!(hash("echo one\n"), hash("echo two\n"));
}

#[test]
fn what_an_action_uses_in_turn_is_an_input() {
    let outer = "runs:\n  using: composite\n  steps:\n    - uses: $/.github/actions/inner\n    - uses: ./.github/actions/outer\n    - run: sh scripts/prepare.sh\n      shell: sh\n";
    let hash = |inner: &str, prepare: &str| {
        job_hash(
            "          - uses: ./.github/actions/outer\n",
            &[
                (".github/actions/outer/action.yml", outer),
                (".github/actions/inner/action.yml", COMPOSITE),
                (".github/actions/inner/run.sh", inner),
                ("scripts/prepare.sh", prepare),
            ],
        )
    };
    let base = hash("echo one\n", "echo prepare\n");
    assert_eq!(base, hash("echo one\n", "echo prepare\n"));
    assert_ne!(
        base,
        hash("echo two\n", "echo prepare\n"),
        "a nested action"
    );
    assert_ne!(
        base,
        hash("echo one\n", "echo again\n"),
        "a script a composite step runs"
    );
}

#[test]
fn a_uses_cigen_cant_place_makes_the_job_always_run() {
    let action = [(".github/actions/check/action.yml", COMPOSITE)];
    for uses in [
        "$/.github/actions/missing",
        "./.github/actions/missing",
        "$/.github/actions/check@v1",
        "./../elsewhere",
        ".github/actions/check",
        "$/",
    ] {
        let steps = format!("          - uses: \"{uses}\"\n");
        assert_ne!(
            job_hash(&steps, &action),
            job_hash(&steps, &action),
            "`uses: {uses}` must never give a hash that can match"
        );
    }
    let escape = "runs:\n  using: composite\n  steps:\n    - run: sh ${{ github.action_path }}/../shared.sh\n      shell: sh\n";
    let steps = "          - uses: $/.github/actions/check\n";
    let files = [(".github/actions/check/action.yml", escape)];
    assert_ne!(
        job_hash(steps, &files),
        job_hash(steps, &files),
        "an action path escape"
    );
}

#[test]
fn remote_actions_keep_a_stable_hash() {
    let steps = "          - uses: actions/setup-node@v4\n          - uses: docker://alpine:3.20\n";
    assert_eq!(job_hash(steps, &[]), job_hash(steps, &[]));
}

/// End to end: the job skips, then runs when the action's script changes.
#[test]
fn editing_a_self_repository_action_makes_the_job_run() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: $/.github/actions/check\n  - name: Run tests\n    run: echo testing\n",
        )
        .write(".github/actions/check/action.yml", COMPOSITE)
        .write(".github/actions/check/run.sh", "echo checking one\n")
        .write("src/lib.rs", "pub fn one() {}\n")
        .generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(
        run.to_string().contains("checking one"),
        "the action ran: {run}"
    );
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(".github/actions/check/run.sh", "echo checking two\n");
    let changed = repo.commit("change the action");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(tests_ran(&run), "{run}");
    assert!(run.to_string().contains("checking two"), "{run}");
}
