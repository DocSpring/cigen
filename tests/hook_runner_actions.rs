//! Round 6 of #558's review: at a version cigen has read, with literal inputs,
//! `pre-commit/action` and `j178/prek-action` run one command, read as a step that runs it: the
//! job hashes the config and editing it makes the job run. Anything else always runs.

mod support;

use support::fixture_repo::FixtureRepo;

/// A pre-commit config whose one local hook runs `entry`.
fn config(entry: &str) -> String {
    format!(
        "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        entry: {entry}\n        language: system\n"
    )
}

/// The job's hash on two runs of one commit, then after its pre-commit config's hook changes.
fn hashes(step: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    hashes_with(step, &[])
}

/// As [`hashes`], with `files` in the repository too.
fn hashes_with(step: &str, files: &[(&str, &str)]) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - {step}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(".pre-commit-config.yaml", &config("echo"))
    .write("ci.yaml", &config("echo"));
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
    let (first, second) = (hash(), hash());
    repo.write(".pre-commit-config.yaml", &config("false"))
        .write("ci.yaml", &config("false"));
    repo.commit("the hook changes");
    (first, second, hash())
}

const PRE_COMMIT: &str = "uses: pre-commit/action@v3.0.1";
const PREK: &str = "uses: j178/prek-action@7b101f8338a08d2bd6fdb3625e4e7692428763a3";

#[test]
fn a_runner_action_read_hashes_its_config() {
    for step in [
        PRE_COMMIT.to_string(),
        "uses: pre-commit/action@2c7b3805fd2a0fd8c1884dcaebf91fc102a13ecd".into(),
        format!("{PRE_COMMIT}\n            with:\n              extra_args: --all-files --verbose"),
        PREK.into(),
        "uses: j178/prek-action@v3.1.0".into(),
        format!(
            "{PREK}\n            with:\n              working-directory: .\n              install-only: false"
        ),
        format!("{PREK}\n            with:\n              extra-args: --all-files --verbose"),
    ] {
        let (first, second, edited) = hashes(&step);
        assert_eq!(first, second, "{step}: should be able to skip");
        assert_ne!(
            first, edited,
            "{step}: editing the config should make the job run"
        );
    }
}

#[test]
fn prek_action_installing_only_runs_no_hook() {
    let step = format!("{PREK}\n            with:\n              install-only: true");
    let (first, second, edited) = hashes(&step);
    assert_eq!(first, second);
    assert_eq!(first, edited, "nothing reads the config");
}

#[test]
fn a_runner_action_cigen_cannot_read_always_runs() {
    for step in [
        "uses: pre-commit/action@v2.0.3".to_string(),
        "uses: pre-commit/action@main".into(),
        "uses: j178/prek-action@v3.1.2".into(),
        "uses: cloudposse/github-action-pre-commit@v4.0.0".into(),
        format!(
            "{PRE_COMMIT}\n            with:\n              extra_args: ${{{{ matrix.args }}}}"
        ),
        format!("{PREK}\n            with:\n              prek-version: ${{{{ vars.PREK }}}}"),
        format!("{PRE_COMMIT}\n            with:\n              extra_args: -c ci/other.yaml"),
        format!("{PREK}\n            with:\n              working-directory: web"),
        format!("{PREK}\n            with:\n              install-only: maybe"),
    ] {
        let (first, second, _) = hashes(&step);
        assert_ne!(first, second, "{step}: should always run");
    }
}

/// GitHub matches input names case-insensitively, so a capitalised key is the input itself.
#[test]
fn a_runner_actions_inputs_are_read_in_any_case() {
    for step in [
        format!("{PRE_COMMIT}\n            with:\n              EXTRA_ARGS: -cci.yaml"),
        format!("{PREK}\n            with:\n              EXTRA-ARGS: -cci.yaml"),
        format!("{PREK}\n            with:\n              Extra_Args: -cci.yaml"),
        format!("{PREK}\n            with:\n              Working-Directory: web"),
        format!("{PREK}\n            with:\n              Install-Only: maybe"),
        // Two spellings of one input.
        format!(
            "{PRE_COMMIT}\n            with:\n              extra_args: --all-files\n              EXTRA_ARGS: -cci.yaml"
        ),
    ] {
        let (first, second, _) = hashes(&step);
        assert_ne!(first, second, "{step}: should always run");
    }
    let step = format!("{PREK}\n            with:\n              INSTALL-ONLY: true");
    let (first, second, edited) = hashes(&step);
    assert_eq!(first, second);
    assert_eq!(first, edited, "{step}: nothing reads the config");
}

/// A `pyproject.toml` that depends on prek holds no prek settings: no workspace mode.
#[test]
fn a_dependency_on_prek_is_no_setting() {
    let pyproject = "[project]\nname = \"x\"\ndependencies = [\"prek>=0.4.11,<0.6\"]\n";
    for files in [
        [("pyproject.toml", pyproject)],
        [("Cargo.toml", "[package]\nname = \"prek-user\"\n")],
    ] {
        let (first, second, edited) = hashes_with(PREK, &files);
        assert_eq!(first, second, "{files:?}: should be able to skip");
        assert_ne!(first, edited, "{files:?}");
    }
    for files in [
        [("pyproject.toml", "[tool.prek]\nrepos = []\n")],
        [("Cargo.toml", "[workspace.metadata.prek]\n")],
        [("pyproject.toml", "prek = [\n")],
    ] {
        let (first, second, _) = hashes_with(PREK, &files);
        assert_ne!(first, second, "{files:?}: should always run");
    }
}
