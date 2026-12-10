//! Round 3 of #558's review: what reaches a git hook runner's commands is read however it's
//! written. A YAML merge key (`<<: *base`) brings in a hook's entry or `repo: local`, an alias
//! spells a lefthook key (`? *k`), an earlier step writes the config, `-c` takes its value
//! attached, a local composite action uses `pre-commit/action`, and lefthook runs its
//! `templates:`, a `files:` command and a script's `runner:`. Each command below loops over a
//! glob, which cigen can't place, so a job that reads it always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// A command cigen can't place: the job that reads it always runs.
const LOOP: &str = "bash -c 'for f in tools/*.sh; do sh $f; done'";

/// Whether the job with `steps` (its `steps:` list) and `files` hashes differently on two runs
/// of one commit: it always runs.
fn always_runs(steps: &str, files: &[(&str, &str)]) -> bool {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/a.sh", "echo a\n");
    for (path, text) in files {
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
    hash() != hash()
}

fn run(command: &str) -> String {
    format!("          - run: {command}\n")
}

/// A pre-commit config whose local hook's entry is `entry`, with `base` and `hook` keys.
fn merged(entry: &str) -> String {
    format!(
        "base: &base\n  entry: \"{entry}\"\n  language: system\nrepos:\n- repo: local\n  hooks:\n  - id: a\n    <<: *base\n"
    )
}

#[test]
fn a_merge_key_or_an_alias_is_read() {
    let pre_commit = run("pre-commit run --all-files");
    let config = merged(&LOOP.replace('"', "\\\""));
    assert!(always_runs(
        &pre_commit,
        &[(".pre-commit-config.yaml", &config)]
    ));
    let control = merged("sh tools/a.sh");
    assert!(!always_runs(
        &pre_commit,
        &[(".pre-commit-config.yaml", &control)]
    ));
    let local = format!(
        "loc: &loc\n  repo: local\nrepos:\n- <<: *loc\n  hooks:\n  - id: a\n    entry: \"{}\"\n    language: system\n",
        LOOP.replace('"', "\\\"")
    );
    assert!(always_runs(
        &pre_commit,
        &[(".pre-commit-config.yaml", &local)]
    ));
    let alias =
        "k: &k root\n? *k\n: client/\npre-commit:\n  commands:\n    a:\n      run: sh tools/a.sh\n";
    assert!(always_runs(
        &run("lefthook run pre-commit"),
        &[("lefthook.yml", alias)]
    ));
}

#[test]
fn a_config_an_earlier_step_writes_or_names_attached_always_runs() {
    let control = "repos:\n- repo: local\n  hooks:\n  - id: a\n    entry: sh tools/a.sh\n    language: system\n";
    let files = [
        (".pre-commit-config.yaml", control),
        ("ci/alt.yaml", control),
    ];
    let copied = format!(
        "{}{}",
        run("cp ci/alt.yaml .pre-commit-config.yaml"),
        run("pre-commit run")
    );
    assert!(always_runs(&copied, &files));
    assert!(!always_runs(&run("pre-commit run"), &files));
    let printed = format!(
        "{}{}",
        run("printf %s x > lefthook-local.yml"),
        run("lefthook run pre-commit")
    );
    assert!(always_runs(&printed, &[]));
    assert!(always_runs(&run("pre-commit run -cci/alt.yaml"), &files));
    // argparse takes a unique prefix of a long option.
    assert!(always_runs(
        &run("pre-commit run --conf ci/alt.yaml"),
        &files
    ));
    assert!(always_runs(
        &run("pre-commit run --confi=ci/alt.yaml"),
        &files
    ));
    assert!(!always_runs(&run("pre-commit run --color never"), &files));
}

#[test]
fn a_runner_action_in_a_local_action_always_runs() {
    let uses = "          - uses: ./.github/actions/pc\n";
    let action = |step: &str| format!("runs:\n  using: composite\n  steps:\n    - {step}\n");
    let pre_commit = action("uses: pre-commit/action@v3.0.1");
    assert!(always_runs(
        uses,
        &[(".github/actions/pc/action.yml", &pre_commit)]
    ));
    // In a local action that one uses.
    let nested = action("uses: ./.github/actions/inner");
    let files = [
        (".github/actions/pc/action.yml", nested.as_str()),
        (".github/actions/inner/action.yml", pre_commit.as_str()),
    ];
    assert!(always_runs(uses, &files));
    // Seven local actions deep, ending in a `run:` or a runner action (round 3).
    for last in [
        "run: pre-commit run --all-files\n      shell: bash",
        "uses: pre-commit/action@v3.0.1",
    ] {
        let mut chain: Vec<(String, String)> = (0..6)
            .map(|at| {
                (
                    format!(".github/actions/a{at}/action.yml"),
                    action(&format!("uses: ./.github/actions/a{}", at + 1)),
                )
            })
            .collect();
        chain.push((".github/actions/a6/action.yml".into(), action(last)));
        let files: Vec<(&str, &str)> = (chain.iter())
            .map(|(path, text)| (path.as_str(), text.as_str()))
            .collect();
        assert!(
            always_runs("          - uses: ./.github/actions/a0\n", &files),
            "{last}"
        );
    }
    let quiet = action("uses: actions/checkout@v4");
    assert!(!always_runs(
        uses,
        &[(".github/actions/pc/action.yml", &quiet)]
    ));
}

#[test]
fn lefthook_templates_files_and_runners_are_read() {
    let lefthook = run("lefthook run pre-commit");
    let quoted = LOOP.replace('\'', "''");
    for (what, config) in [
        (
            "a template",
            format!(
                "templates:\n  wrap: '{quoted}'\npre-commit:\n  commands:\n    a:\n      run: '{{wrap}}'\n"
            ),
        ),
        (
            "a files command",
            format!(
                "pre-commit:\n  commands:\n    a:\n      files: '{quoted}'\n      run: echo {{files}}\n"
            ),
        ),
        (
            "a script's runner",
            format!("pre-commit:\n  scripts:\n    a.sh:\n      runner: '{quoted}'\n"),
        ),
    ] {
        assert!(
            always_runs(&lefthook, &[("lefthook.yml", &config)]),
            "{what}"
        );
    }
    let quiet = "templates:\n  wrap: sh tools/a.sh\npre-commit:\n  commands:\n    a:\n      run: '{wrap}'\n";
    assert!(!always_runs(&lefthook, &[("lefthook.yml", quiet)]));
}

/// Round 4: a local composite action's step whose program word is an expression or a variable
/// may run a hook runner, as in a job's own steps (u30, u31, u32); a literal program under an
/// expanded directory, or a variable that's only an argument, stays hashable.
#[test]
fn a_computed_program_in_a_local_action_always_runs() {
    let uses = "          - uses: ./.github/actions/x\n";
    let action = |inputs: &str, step: &str| {
        format!(
            "name: x\n{inputs}runs:\n  using: composite\n  steps:\n    - {step}\n      shell: bash\n"
        )
    };
    let pre_commit = [(".pre-commit-config.yaml", "repos: []\n")];
    let default = action(
        "inputs:\n  tool:\n    default: pre-commit\n",
        "run: ${{ inputs.tool }} run --all-files",
    );
    let given = action(
        "inputs:\n  tool:\n    default: echo\n",
        "run: ${{ inputs.tool }} run --all-files",
    );
    let env = action(
        "",
        "run: $T run --all-files\n      env:\n        T: pre-commit",
    );
    let with = "          - uses: ./.github/actions/x\n            with:\n              tool: pre-commit\n";
    for (steps, text) in [(uses, &default), (with, &given), (uses, &env)] {
        let files = [
            pre_commit[0],
            (".github/actions/x/action.yml", text.as_str()),
        ];
        assert!(always_runs(steps, &files), "{text}");
    }
    for run in [
        "run: $GITHUB_ACTION_PATH/check.sh",
        "run: ${{ github.action_path }}/check.sh",
        "run: echo \"$T\"",
    ] {
        let text = action("", run);
        let files = [
            pre_commit[0],
            (".github/actions/x/action.yml", text.as_str()),
            (".github/actions/x/check.sh", "echo ok\n"),
        ];
        assert!(!always_runs(uses, &files), "{run}");
    }
}
