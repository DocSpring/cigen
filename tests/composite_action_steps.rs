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
        // A package runner fetching whatever release the registry has (#725).
        "npx -y create-thing",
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
/// `strict_inputs: false` the job always runs, as a job step or inside an action. So does a
/// `foreach` whose command moves one; any other `foreach` is set aside.
#[test]
fn a_submodule_update_to_the_branch_tip_always_runs() {
    let run = "git submodule update --init --remote";
    let mut cases = Vec::new();
    // Whatever git options come before `submodule` (#729's review), and `foreach`, whose command
    // may move a submodule too.
    for run in [
        run,
        "git -c http.extraHeader=x submodule update --remote",
        "git -C vendor/lib submodule update --remote",
        // Behind a wrapper, git's own words are read where it runs.
        "env GIT_TERMINAL_PROMPT=0 git -c http.extraHeader=x submodule update --remote",
        // A `foreach` command that moves `HEAD` (#729's review).
        "git submodule foreach git pull",
        "git submodule foreach --recursive git checkout main",
        "git submodule foreach 'git fetch && git reset --hard origin/main'",
    ] {
        cases.push((format!("  - run: {run}\n"), vec![], false));
        cases.push((USES.to_string(), vec![("x", composite(run))], false));
    }
    // A `foreach` command that leaves `HEAD` at the pin is set aside, as on main.
    for run in [
        "git submodule foreach --recursive git clean -ffdx",
        "git submodule foreach git reset --hard",
        "git submodule foreach 'git lfs pull'",
    ] {
        cases.push((format!("  - run: {run}\n"), vec![], true));
        cases.push((USES.to_string(), vec![("x", composite(run))], true));
    }
    for (uses, actions, skips) in cases {
        let actions: Vec<(&str, &str)> = (actions.iter())
            .map(|(dir, text)| (*dir, text.as_str()))
            .collect();
        let repo = repo(&uses, &actions);
        let config = repo.path().join(".cigen/config.yml");
        std::fs::write(&config, "strict_inputs: false\nprovider: github\n").unwrap();
        repo.commit("set strict reading aside");
        // A hash used once makes the job run every time, the same commit or not.
        assert_eq!(hash(&repo) == hash(&repo), skips, "{uses} {actions:?}");
    }
}

/// An action's last step that writes an environment file leaves the steps before it read
/// (#729's review): those run before the write. A step after it is refused, as on main (#529).
#[test]
fn a_later_steps_environment_write_leaves_earlier_steps_read() {
    let action = "name: x\nruns:\n  using: composite\n  steps:\n    - run: echo installing\n      shell: bash\n    - run: echo \"path=$(pwd)\" >> \"$GITHUB_OUTPUT\"\n      shell: bash\n    - run: echo \"X=1\" >> \"$GITHUB_ENV\"\n      shell: bash\n";
    repo(USES, &[("x", action)]).generate();
}

/// `working-directory: ${{ inputs.dir }}` with an empty default runs in the workspace, and a
/// matrix value the caller passes reads as a job step's does (#729's review).
#[test]
fn an_empty_directory_and_a_matrix_value_read() {
    let action = "name: x\ninputs:\n  dir:\n    default: \"\"\n  v:\n    required: false\n  e:\n    required: false\nruns:\n  using: composite\n  steps:\n    - working-directory: ${{ inputs.dir }}\n      shell: bash\n      run: echo ${{ inputs.v }} ${{ inputs.e }}\n";
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: \"src/**\"\ngithub:\n  strategy:\n    matrix:\n      node: [18, 20]\n      environment: [staging]\nsteps:\n  - uses: ./.github/actions/x\n    with:\n      v: ${{ matrix.node }}\n      e: ${{ matrix.environment }}\n  - name: Run tests\n    run: echo testing\n",
        )
        .write(".github/actions/x/action.yml", action)
        .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo.generate();
}

/// A `working-directory` passed as `""` to an action cigen doesn't read is refused as on main,
/// and the refusal names it rather than showing an empty reason (#729's review).
#[test]
fn an_empty_directory_passed_on_is_named() {
    let uses = "  - uses: some-org/setup@v1\n    with:\n      working-directory: \"\"\n";
    let error = repo(uses, &[])
        .try_generate()
        .expect_err("an empty directory");
    assert!(error.contains("`working-directory: \"\"`"), "{error}");
}

/// An input whose default climbs above the workspace root (`${{ github.workspace }}/../.npmrc`)
/// is a download outside the project, as the same text in a job step is (#731).
#[test]
fn a_default_above_the_workspace_is_refused() {
    let action = "name: x\ninputs:\n  out:\n    default: ${{ github.workspace }}/../.npmrc\nruns:\n  using: composite\n  steps:\n    - shell: bash\n      run: curl -fsSL https://example.com/npmrc -o \"${{ inputs.out }}\"\n";
    let error = repo(USES, &[("x", action)])
        .try_generate()
        .expect_err("a download above the workspace");
    assert!(support::says_refused(&error), "{error}");
}
