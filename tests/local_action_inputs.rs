//! #649: a local action's `${{ inputs.X }}` takes the call's `with:` value, or else the input's
//! default, so a script a `run:` names through an input is hashed; a `run:` given an input cigen
//! can't know makes the job always run.

mod support;

use support::fixture_repo::FixtureRepo;

/// `cigen hash --job test` twice, in a repository holding `files`, with the job's `steps`.
fn hashes(steps: &str, files: &[(&str, &str)]) -> (String, String) {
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
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    (hash(), hash())
}

fn action(inputs: &str, run: &str) -> String {
    format!(
        "name: x\n{inputs}runs:\n  using: composite\n  steps:\n    - run: {run}\n      shell: bash\n"
    )
}

const USES: &str = "          - uses: ./.github/actions/x\n";

/// Whether an edit to `tools/a.sh` changes the job's hash, for the action text and steps given.
fn script_counts(steps: &str, action: &str) -> bool {
    let files = |script| {
        [
            (".github/actions/x/action.yml", action),
            ("tools/a.sh", script),
        ]
    };
    let (one, again) = hashes(steps, &files("echo a\n"));
    assert_eq!(one, again, "{action}");
    one != hashes(steps, &files("exit 1\n")).0
}

#[test]
fn a_script_an_input_names_is_hashed() {
    let default = action(
        "inputs:\n  cmd:\n    default: sh tools/a.sh\n",
        "${{ inputs.cmd }}",
    );
    assert!(script_counts(USES, &default));
    let argument = action(
        "inputs:\n  script:\n    default: tools/a.sh\n",
        "sh ${{ inputs.script }}",
    );
    assert!(script_counts(USES, &argument));
    // The call's value, over the default, in any case: only the action's `run:` makes it a path,
    // so the call's own text names nothing.
    let given = action(
        "inputs:\n  name:\n    default: b\n",
        "sh tools/${{ inputs.NAME }}.sh",
    );
    let with = "          - uses: ./.github/actions/x\n            with:\n              Name: a\n";
    assert!(script_counts(with, &given));
    // An expression split over lines.
    let split = action(
        "inputs:\n  name:\n    default: a\n",
        "|-\n        sh tools/${{\n          inputs.name\n        }}.sh",
    );
    assert!(script_counts(USES, &split));
    // Called twice with different inputs: the second call's script counts too, though only the
    // action's `run:` makes the value a path.
    let twice = "          - uses: ./.github/actions/x\n            with:\n              name: b\n          \
                 - uses: ./.github/actions/x\n            with:\n              name: a\n";
    let named = action(
        "inputs:\n  name:\n    default: b\n",
        "sh tools/${{ inputs.name }}.sh",
    );
    assert!(script_counts(twice, &named));
    // An input read only by `if:` leaves the job hashable.
    let guarded = "name: x\ninputs:\n  flag:\n    default: 'true'\nruns:\n  using: composite\n  steps:\n    - run: echo ok\n      \
                   if: ${{ inputs.flag == 'true' }}\n      shell: bash\n";
    let files = [(".github/actions/x/action.yml", guarded)];
    let (one, again) = hashes(USES, &files);
    assert_eq!(one, again);
}

#[test]
fn a_run_given_an_unknown_input_always_runs() {
    for (steps, text) in [
        (USES.to_string(), action("inputs:\n  cmd:\n    default: ${{ github.workspace }}/a.sh\n", "${{ inputs.cmd }}")),
        (
            "          - uses: ./.github/actions/x\n            with:\n              cmd: ${{ matrix.tool }}\n".to_string(),
            action("inputs:\n  cmd:\n    default: echo\n", "${{ inputs.cmd }} run"),
        ),
        (USES.to_string(), action("", "${{ inputs.cmd || 'sh tools/a.sh' }}")),
        (USES.to_string(), action("", "${{ format('}}{0}', inputs.cmd) }}")),
    ] {
        let files = [(".github/actions/x/action.yml", text.as_str()), ("tools/a.sh", "echo a\n")];
        let (one, again) = hashes(&steps, &files);
        assert_ne!(one, again, "{text}");
    }
}

/// An input cigen can't know that reaches a command through `env:` or `shell:` always runs; one
/// in an `env:` the `run:` doesn't read leaves the job hashable.
#[test]
fn an_unknown_input_in_env_or_shell_always_runs() {
    let with = "          - uses: ./.github/actions/x\n            with:\n              name: ${{ vars.NAME }}\n";
    let step = |rest: &str| {
        format!(
            "name: x\ninputs:\n  name:\n    default: a\nruns:\n  using: composite\n  steps:\n    - {rest}\n"
        )
    };
    let env = step(
        "run: sh \"$SCRIPT\"\n      shell: bash\n      env:\n        SCRIPT: tools/${{ inputs.name }}.sh",
    );
    let shell = step("run: x\n      shell: sh tools/${{ inputs.name }}.sh {0}");
    let token = step(
        "run: gh pr list\n      shell: bash\n      env:\n        GH_TOKEN: ${{ inputs.name }}",
    );
    // Read by a script the step runs, or by a nested action's step.
    let script = step(
        "run: sh tools/b.sh\n      shell: bash\n      env:\n        SCRIPT: tools/${{ inputs.name }}.sh",
    );
    let nested = step(
        "uses: ./.github/actions/inner\n      env:\n        SCRIPT: tools/${{ inputs.name }}.sh",
    );
    for (text, always) in [
        (&env, true),
        (&shell, true),
        (&token, false),
        (&script, true),
        (&nested, true),
    ] {
        let inner = "name: inner\nruns:\n  using: composite\n  steps:\n    - run: sh \"$SCRIPT\"\n      shell: bash\n";
        let files = [
            (".github/actions/x/action.yml", text.as_str()),
            (".github/actions/inner/action.yml", inner),
            ("tools/b.sh", "sh \"$SCRIPT\"\n"),
        ];
        let (one, again) = hashes(with, &files);
        assert_eq!(one != again, always, "{text}");
    }
}

/// An action called again with other inputs is read again, at most 16 times; past that the job
/// always runs.
#[test]
fn an_action_called_with_many_inputs_always_runs() {
    let named = action(
        "inputs:\n  name:\n    default: a\n",
        "sh tools/${{ inputs.name }}.sh",
    );
    let calls = |count: usize| {
        (0..count)
            .map(|n| format!("          - uses: ./.github/actions/x\n            with:\n              name: n{n}\n"))
            .collect::<String>()
    };
    let files = [(".github/actions/x/action.yml", named.as_str())];
    let (one, again) = hashes(&calls(16), &files);
    assert_eq!(one, again);
    let (one, again) = hashes(&calls(17), &files);
    assert_ne!(one, again);
}
