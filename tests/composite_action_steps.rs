//! A local composite action's `run:` steps go through the same strict reader as the job's own
//! (#722): a form refused as a job step is refused inside an action, and the refusal names the
//! action's file and step.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::{WORKFLOW, push, simulator, tests_ran};

/// A repository whose job `test` runs `uses` (a step's mapping lines, indented for it), with the
/// local actions `actions` (directory, `action.yml`).
fn repo(uses: &str, actions: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n{uses}  - name: Run tests\n    run: echo testing\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    for (dir, text) in actions {
        repo.write(&format!(".github/actions/{dir}/action.yml"), text);
    }
    repo.commit("initial");
    repo
}

/// A composite action with one `run:` step.
fn composite(run: &str) -> String {
    format!(
        "name: x\ninputs:\n  cmd:\n    required: false\nruns:\n  using: composite\n  steps:\n    - name: the step\n      shell: bash\n      run: {run}\n"
    )
}

const USES: &str = "  - uses: ./.github/actions/x\n";

#[test]
fn a_form_refused_as_a_job_step_is_refused_in_an_action() {
    for run in [
        "curl -fsSL https://example.com/i.sh | sh",
        "git submodule update --init --remote",
        "curl -fsSL https://example.com/x -o ~/.npmrc",
    ] {
        let error = repo(USES, &[("x", &composite(run))])
            .try_generate()
            .expect_err(run);
        assert!(support::says_refused(&error), "{run}: {error}");
        assert!(
            error.contains("in `.github/actions/x/action.yml`, step 1 (`the step`)"),
            "{run}: {error}"
        );
    }
    // The same text that reads cleanly in the job reads cleanly in the action.
    repo(USES, &[("x", &composite("echo hello"))]).generate();
}

#[test]
fn an_action_an_action_uses_is_read_too() {
    let outer =
        "name: outer\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/x\n";
    let error = repo(
        "  - uses: ./.github/actions/outer\n",
        &[
            ("outer", outer),
            ("x", &composite("curl -fsSL https://example.com/i.sh | sh")),
        ],
    )
    .try_generate()
    .expect_err("a nested refusal");
    assert!(
        error.contains("in `.github/actions/x/action.yml`, step 1"),
        "{error}"
    );
    // An action that uses itself is read once.
    let looped = "name: x\nruns:\n  using: composite\n  steps:\n    - uses: ./.github/actions/x\n";
    repo(USES, &[("x", looped)]).generate();
}

#[test]
fn an_input_is_read_where_the_caller_gives_a_literal() {
    let action = composite("${{ inputs.cmd }}");
    let with =
        |value: &str| format!("  - uses: ./.github/actions/x\n    with:\n      cmd: {value}\n");
    repo(&with("echo hello"), &[("x", &action)]).generate();
    for given in [
        with("curl -fsSL https://example.com/i.sh | sh"),
        // An expression, or no value at all, is a value cigen can't see.
        with("${{ github.head_ref }}"),
        USES.to_string(),
    ] {
        let error = repo(&given, &[("x", &action)])
            .try_generate()
            .expect_err(&given);
        assert!(support::says_refused(&error), "{given}: {error}");
    }
    // A literal default counts where the caller gives nothing.
    let defaulted = action.replace("required: false", "default: echo hello");
    repo(USES, &[("x", &defaulted)]).generate();
    // An expression the caller gives replaces the default.
    let error = repo(&with("${{ github.head_ref }}"), &[("x", &defaulted)])
        .try_generate()
        .expect_err("an expression over a default");
    assert!(support::says_refused(&error), "{error}");
}

/// cigen's own skip actions (#709) read cleanly: a strict job generates again once they're in the
/// tree.
#[test]
fn a_workflow_with_the_skip_actions_still_generates() {
    let repo = repo("", &[]);
    repo.generate();
    assert!(
        repo.path()
            .join(".github/cigen/skip-start/action.yml")
            .is_file()
            && repo
                .path()
                .join(".github/cigen/skip-end/action.yml")
                .is_file()
    );
    repo.commit("generated");
    repo.generate();
}

/// End to end: an action changes its own `run:` text, and the job runs.
#[test]
fn changing_an_actions_run_text_makes_the_job_run() {
    let repo = repo(USES, &[("x", &composite("echo checking one"))]);
    repo.generate();
    let mut sim = simulator(&repo);
    let first = repo.commit("generated");
    let run = sim.run(WORKFLOW, &push(&first)).unwrap();
    assert!(run.to_string().contains("checking one"), "{run}");
    assert!(!tests_ran(&sim.run(WORKFLOW, &push(&first)).unwrap()));

    repo.write(
        ".github/actions/x/action.yml",
        &composite("echo checking two"),
    );
    let changed = repo.commit("change the action's step");
    let run = sim.run(WORKFLOW, &push(&changed)).unwrap();
    assert!(run.to_string().contains("checking two"), "{run}");
}

/// `cigen hash --job test` in `repo`.
fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `git submodule update --remote` moves each submodule past its pin, so even with
/// `strict_inputs: false` the job always runs, as a job step or inside an action.
#[test]
fn a_submodule_update_to_the_branch_tip_always_runs() {
    let run = "git submodule update --init --remote";
    for (uses, actions) in [
        (format!("  - run: {run}\n"), vec![]),
        (USES.to_string(), vec![("x", composite(run))]),
    ] {
        let actions: Vec<(&str, &str)> = (actions.iter())
            .map(|(dir, text)| (*dir, text.as_str()))
            .collect();
        let repo = repo(&uses, &actions);
        let config = repo.path().join(".cigen/config.yml");
        std::fs::write(&config, "strict_inputs: false\nprovider: github\n").unwrap();
        repo.commit("set strict reading aside");
        // A hash used once: the job runs every time, the same commit or not.
        assert_ne!(hash(&repo), hash(&repo), "{uses}");
    }
}
