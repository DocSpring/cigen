//! Round 6 of #558's review: a local action that calls itself, directly or through another,
//! with other inputs runs other steps, so they're read too. A hook runner one of them runs is
//! found, and editing its config makes the job run. One called through more than 16 local
//! actions always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// A pre-commit config whose one local hook runs `entry`.
fn config(entry: &str) -> String {
    format!(
        "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        entry: {entry}\n        language: system\n"
    )
}

/// The job's hash on two runs of one commit, then after its pre-commit config's hook changes.
fn hashes(actions: &[(&str, &str)]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: ./.github/actions/x\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(".pre-commit-config.yaml", &config("echo"));
    for (path, text) in actions {
        repo.write(path, text);
    }
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        output.stdout
    };
    let (first, second) = (hash(), hash());
    repo.write(".pre-commit-config.yaml", &config("false"));
    repo.commit("the hook changes");
    (first, second, hash())
}

/// The action reaches `pre-commit run` only through a call with other inputs: the job's hash
/// holds the config, so editing it makes the job run.
fn reaches_the_config(actions: &[(&str, &str)]) {
    let (first, second, edited) = hashes(actions);
    assert_eq!(first, second, "the job should be able to skip");
    assert_ne!(first, edited, "editing the config should make the job run");
}

/// `x` runs `${{ inputs.tool }}`, `echo` by default; only its call to itself passes `pre-commit`.
#[test]
fn an_action_calling_itself_with_other_inputs_is_read_again() {
    let x = "name: x\ninputs:\n  tool:\n    default: echo\n  nested:\n    default: 'no'\nruns:\n  using: composite\n  steps:\n    \
             - if: inputs.nested != 'yes'\n      uses: ./.github/actions/x\n      with:\n        tool: pre-commit\n        nested: 'yes'\n    \
             - run: ${{ inputs.tool }} run --all-files\n      shell: bash\n";
    reaches_the_config(&[(".github/actions/x/action.yml", x)]);
}

/// `x` calls `y`, and `y` calls `x` back with `tool: pre-commit`.
#[test]
fn an_action_called_back_with_other_inputs_is_read_again() {
    let x = "name: x\ninputs:\n  tool:\n    default: echo\n  stop:\n    default: 'no'\nruns:\n  using: composite\n  steps:\n    \
             - if: inputs.stop != 'yes'\n      uses: ./.github/actions/y\n    - run: ${{ inputs.tool }} run\n      shell: bash\n";
    let y = "name: y\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/x\n      with:\n        tool: pre-commit\n        stop: 'yes'\n";
    reaches_the_config(&[
        (".github/actions/x/action.yml", x),
        (".github/actions/y/action.yml", y),
    ]);
}

/// An action that calls itself with an input that grows on every call is read 16 deep, then
/// the job always runs.
#[test]
fn an_action_called_more_than_16_deep_always_runs() {
    let x = "name: x\ninputs:\n  n:\n    default: ''\nruns:\n  using: composite\n  steps:\n    \
             - uses: ./.github/actions/x\n      with:\n        n: ${{ inputs.n }}1\n";
    let (first, second, _) = hashes(&[(".github/actions/x/action.yml", x)]);
    assert_ne!(first, second);
}

/// A refusal in a nested local action names the innermost action, once.
#[test]
fn a_nested_refusal_names_the_innermost_action_once() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - uses: ./.github/actions/x\n",
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(
        ".github/actions/x/action.yml",
        "name: x\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/y\n",
    )
    .write(
        ".github/actions/y/action.yml",
        "name: y\nruns:\n  using: composite\n  steps:\n    - run: $T run\n      shell: bash\n",
    );
    repo.commit("a job");
    let output = (support::cigen().current_dir(repo.path()))
        .args(["validate"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("(`$T run`), in a step of the local action `./.github/actions/y`"),
        "{text}"
    );
    assert_eq!(
        text.matches(", in a step of the local action").count(),
        1,
        "{text}"
    );
}
