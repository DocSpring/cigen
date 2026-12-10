//! #544: `pre-commit run` and `lefthook run` read a config no step names and run the hooks it
//! names. The config, the project files it names and lefthook's script directories count as
//! inputs: editing one changes the hash. Editing a file the step doesn't reach doesn't.

mod support;

use support::fixture_repo::FixtureRepo;

const PRE_COMMIT: &str = "repos:\n  - repo: local\n    hooks:\n      - id: lint\n        name: lint\n        \
                          entry: tools/lint.sh\n        language: script\n";
const LEFTHOOK: &str =
    "pre-commit:\n  commands:\n    lint:\n      run: ./tools/lint.sh {staged_files}\n";

/// The job's hash with `command` as its step, before and after editing `edited`.
fn hashes(command: &str, edited: &str) -> (String, String) {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
             inputs: ['src/**']\n        steps:\n          - run: {command}\n"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n")
    .write(".pre-commit-config.yaml", PRE_COMMIT)
    .write("lefthook.yml", LEFTHOOK)
    .write(".lefthook/pre-commit/check.sh", "echo check\n")
    .write("tools/lint.sh", "echo lint\n")
    .write("tools/other.sh", "echo other\n");
    repo.commit("a job");
    let hash = || {
        let output = (support::cigen().current_dir(repo.path()))
            .args(["hash", "--job", "test"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let before = hash();
    std::fs::write(repo.path().join(edited), "echo edited\n").unwrap();
    repo.commit("an edit");
    (before, hash())
}

#[test]
fn a_hook_runners_config_and_what_it_names_are_inputs() {
    for (command, edited) in [
        ("pre-commit run --all-files", ".pre-commit-config.yaml"),
        ("pre-commit run --all-files", "tools/lint.sh"),
        ("uvx prek run --all-files", ".pre-commit-config.yaml"),
        ("~/.local/bin/pre-commit run", ".pre-commit-config.yaml"),
        ("python -m pre_commit run", "tools/lint.sh"),
        ("lefthook run pre-commit", "lefthook.yml"),
        ("npx lefthook run pre-commit", "tools/lint.sh"),
        ("lefthook run pre-commit", ".lefthook/pre-commit/check.sh"),
    ] {
        let (before, after) = hashes(command, edited);
        assert_ne!(before, after, "{command}: editing {edited} left the hash");
    }
}

#[test]
fn files_no_runner_reaches_stay_out() {
    for (command, edited) in [
        ("pre-commit run --all-files", "tools/other.sh"),
        ("cargo test", ".pre-commit-config.yaml"),
        ("cargo test", "lefthook.yml"),
    ] {
        let (before, after) = hashes(command, edited);
        assert_eq!(before, after, "{command}: editing {edited} moved the hash");
    }
}
