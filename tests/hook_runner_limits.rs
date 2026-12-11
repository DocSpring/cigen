//! #544, round 1 of #558's review: a git hook runner feature cigen doesn't model makes the job
//! always run (two hashes of one commit differ), and every runner name and config name in the
//! runners' docs is read.

mod support;

use support::fixture_repo::FixtureRepo;

const PRE_COMMIT: &str = "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        \
                          entry: tools/lint.sh\n        language: script\n";
const LEFTHOOK: &str = "pre-commit:\n  commands:\n    lint:\n      run: ./tools/lint.sh\n";

/// A job whose steps are `steps` (YAML list items) with `files`, committed.
fn repo(steps: &str, files: &[(&str, &str)]) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write("tools/lint.sh", "echo lint\n");
    for (path, text) in files {
        repo.write(path, text);
    }
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = (support::cigen().current_dir(repo.path()))
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// A `run:` step.
fn run(command: &str) -> String {
    format!("          - run: {command}\n")
}

fn always_runs(steps: &str, files: &[(&str, &str)]) -> bool {
    let repo = repo(steps, files);
    hash(&repo) != hash(&repo)
}

#[test]
fn what_cigen_doesnt_model_always_runs() {
    let pc = (".pre-commit-config.yaml", PRE_COMMIT);
    let lh = |text: &'static str| ("lefthook.yml", text);
    let action =
        "runs:\n  using: composite\n  steps:\n    - run: pre-commit run\n      shell: bash\n";
    for (what, steps, files) in [
        ("-c", run("pre-commit run -c ci/hooks.yaml"), vec![pc, ("ci/hooks.yaml", PRE_COMMIT)]),
        ("--config=", run("pre-commit run --config=ci/hooks.yaml"), vec![pc]),
        ("prek --cd", run("prek --cd sub run"), vec![pc]),
        ("LEFTHOOK_CONFIG", run("LEFTHOOK_CONFIG=ci.yml lefthook run pre-commit"), vec![lh(LEFTHOOK)]),
        (
            "LEFTHOOK_CONFIG in env",
            "          - run: lefthook run pre-commit\n            env:\n              LEFTHOOK_CONFIG: ci.yml\n".into(),
            vec![lh(LEFTHOOK)],
        ),
        (
            "working-directory",
            "          - run: pre-commit run\n            working-directory: sub\n".into(),
            vec![pc, ("sub/x.txt", "x\n")],
        ),
        ("cd", run("cd sub && pre-commit run --all-files"), vec![pc, ("sub/x.txt", "x\n")]),
        ("prek nested", run("prek run"), vec![pc, ("web/.pre-commit-config.yaml", PRE_COMMIT)]),
        ("prek nested toml", run("prek run"), vec![pc, ("web/prek.toml", "")]),
        ("[tool.prek]", run("prek run"), vec![("pyproject.toml", "[tool.prek]\nrepos = []\n")]),
        ("extends", run("lefthook run pre-commit"), vec![lh("extends:\n  - ci/more.yml\n")]),
        (
            "extends in TOML",
            run("lefthook run pre-commit"),
            vec![("lefthook.toml", "extends = [\"ci/more.toml\"]\n")],
        ),
        ("remotes", run("lefthook run pre-commit"), vec![lh("remotes:\n  - git_url: x\n")]),
        ("source_dir", run("lefthook run pre-commit"), vec![lh("source_dir: hooks/\n")]),
        ("root", run("lefthook run pre-commit"), vec![lh("pre-commit:\n  commands:\n    a:\n      root: web/\n")]),
        ("pre-commit/action at a version cigen hasn't read", "          - uses: pre-commit/action@v2.0.3\n".into(), vec![pc]),
        (
            "local action",
            "          - uses: ./.github/actions/hooks\n".into(),
            vec![pc, (".github/actions/hooks/action.yml", action)],
        ),
    ] {
        assert!(always_runs(&steps, &files), "{what}: skips");
    }
}

#[test]
fn a_runner_that_runs_no_hook_stays_hashable() {
    for steps in [
        run("cd sub && pre-commit install"),
        run("cd sub && make"),
        run("echo lefthook run"),
    ] {
        let files = [
            (".pre-commit-config.yaml", PRE_COMMIT),
            ("sub/x.txt", "x\n"),
        ];
        assert!(!always_runs(&steps, &files), "{steps}: always runs");
    }
}

#[test]
fn every_documented_name_and_launcher_is_read() {
    for (command, config, text) in [
        (
            "uvx pre-commit@4.0.1 run",
            ".pre-commit-config.yaml",
            PRE_COMMIT,
        ),
        (
            "pipx run pre-commit==4.0.1 run",
            ".pre-commit-config.yaml",
            PRE_COMMIT,
        ),
        (
            "sh -c 'pre-commit run'",
            ".pre-commit-config.yaml",
            PRE_COMMIT,
        ),
        (
            "prek run",
            "prek.toml",
            "[[repos]]\nrepo = \"local\"\nentry = \"tools/lint.sh\"\n",
        ),
        (
            "npx lefthook@1.11.0 run pre-commit",
            "lefthook.yml",
            LEFTHOOK,
        ),
        (
            "lefthook run pre-commit",
            ".config/lefthook.jsonc",
            LEFTHOOK,
        ),
        (
            "lefthook run pre-commit",
            "lefthook-local.toml",
            "[pre-commit.commands.lint]\nrun = \"./tools/lint.sh\"\n",
        ),
        ("lefthook run pre-commit", ".lefthook-local.json", LEFTHOOK),
    ] {
        for edited in [config, "tools/lint.sh"] {
            let repo = repo(&run(command), &[(config, text)]);
            let before = hash(&repo);
            assert_eq!(before, hash(&repo), "{command}: always runs");
            // Appended, so the config still names the script.
            let path = repo.path().join(edited);
            let text = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, format!("{text}\n# edited\n")).unwrap();
            repo.commit("an edit");
            assert_ne!(
                before,
                hash(&repo),
                "{command} with {config}: editing {edited} left the hash"
            );
        }
    }
}

/// lefthook runs the scripts under `.lefthook/<hook>/` that its config's `scripts:` name.
#[test]
fn a_lefthook_script_is_an_input() {
    let config = "pre-commit:\n  scripts:\n    lint.sh:\n      runner: sh\n";
    let script = ".lefthook/pre-commit/lint.sh";
    let repo = repo(
        &run("lefthook run pre-commit"),
        &[("lefthook.yml", config), (script, "echo lint\n")],
    );
    let before = hash(&repo);
    assert_eq!(before, hash(&repo), "always runs");
    std::fs::write(repo.path().join(script), "echo edited\n").unwrap();
    repo.commit("an edit");
    assert_ne!(before, hash(&repo), "editing {script} left the hash");
}

/// A runner a command parameter names is read with each value the parameter takes.
#[test]
fn a_runner_a_command_parameter_names_is_read() {
    let command = "parameters:\n  tool: { type: string, default: 'true' }\nsteps:\n  - run: << parameters.tool >> run\n";
    for edited in [".pre-commit-config.yaml", "tools/lint.sh"] {
        let repo = repo(
            "          - hooks: { tool: prek }\n",
            &[
                (".pre-commit-config.yaml", PRE_COMMIT),
                (".cigen/commands/hooks.yml", command),
            ],
        );
        let before = hash(&repo);
        assert_eq!(before, hash(&repo), "always runs");
        let path = repo.path().join(edited);
        let text = std::fs::read_to_string(&path).unwrap();
        std::fs::write(&path, format!("{text}\n# edited\n")).unwrap();
        repo.commit("an edit");
        assert_ne!(before, hash(&repo), "editing {edited} left the hash");
    }
}
