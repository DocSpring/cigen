//! `cigen validate` and `cigen generate` on command inputs (#242): a planned job's command that
//! reads a variable only the job sets gets a warning, and a `name:` on a job with no skip flow,
//! which has no hash step to set it, is an error.

mod support;

use support::fixture_repo::FixtureRepo;
use support::replay_history::IMAGE;

fn cigen() -> assert_cmd::Command {
    let mut command = support::cigen();
    command.env_remove("CIGEN_COMMAND_OUTPUTS_FILE");
    command
}

/// `cigen validate` warns when a planned job's command reads a variable only the job sets: the
/// plan runs the command without it.
#[test]
fn validate_warns_about_a_variable_only_the_job_sets() {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      test:\n        \
             {IMAGE}\n        env:\n          RELEASE_REPO: cli/cli\n        inputs: ['src/**', \
             {{ command: 'gh release view --repo \"${{RELEASE_REPO}}\"', timeout: 10 }}]\n        \
             steps:\n          - run: echo tested\n"
        ),
    )
    .write("src/lib.rs", "v1");
    repo.commit("initial");
    let output = cigen()
        .args(["validate", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let warnings: Vec<&serde_json::Value> = report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "command_reads_job_env")
        .collect();
    assert_eq!(warnings.len(), 1, "{report}");
    let message = warnings[0]["message"].as_str().unwrap();
    assert!(message.contains("job `test`"), "{message}");
    assert!(message.contains("`$RELEASE_REPO`"), "{message}");
}

/// A job with `always_run: true` has no skip flow, so no hash step sets its command's `name:`:
/// both `validate` and `generate` refuse it, naming the job and the reason.
#[test]
fn a_name_on_a_job_without_a_skip_flow_is_an_error() {
    let config = |name: &str| {
        format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      nightly:\n        {IMAGE}\n        \
             always_run: true\n        inputs: ['src/**', {{ command: 'date -u +%F'{name} }}]\n        \
             steps:\n          - run: echo built\n"
        )
    };
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", &config(", name: TODAY"))
        .write("src/lib.rs", "v1");
    repo.commit("initial");
    for command in ["validate", "generate"] {
        let output = cigen()
            .arg(command)
            .current_dir(repo.path())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{command}: {stderr}");
        assert!(
            stderr.contains("job `nightly` has a command input with `name: TODAY`"),
            "{command}: {stderr}"
        );
        assert!(
            stderr.contains("it sets `always_run`"),
            "{command}: {stderr}"
        );
    }
    // Without `name:`, the command input only moves the hash: nothing to refuse.
    repo.write("cigen.yml", &config(""));
    let output = cigen()
        .arg("validate")
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// A `name:` that would point later steps at programs or scripts (`PATH`, `BASH_ENV`,
/// `LD_PRELOAD`, `CC`) is refused: the command's output could name a project directory the job
/// doesn't hash, and the job would skip after its programs changed. A step's own `$GITHUB_ENV`
/// line may not set them to a value cigen can't read either.
#[test]
fn a_name_that_changes_what_later_commands_run_is_an_error() {
    for (name, command) in [
        ("PATH", "echo \"$PWD/tools:/usr/bin:/bin\""),
        ("BASH_ENV", "echo \"$PWD/tools/env.sh\""),
        ("LD_PRELOAD", "echo \"$PWD/tools/x.so\""),
        ("CC", "echo \"$PWD/tools/cc\""),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            "cigen.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        {IMAGE}\n        \
                 inputs: ['src/**', {{ command: '{command}', name: {name} }}]\n        steps:\n          \
                 - run: make\n"
            ),
        )
        .write("src/lib.rs", "v1");
        repo.commit("initial");
        let output = cigen()
            .arg("validate")
            .current_dir(repo.path())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{name}: {stderr}");
        assert!(
            stderr.contains(&format!("can't be `{name}`")),
            "{name}: {stderr}"
        );
    }
}
