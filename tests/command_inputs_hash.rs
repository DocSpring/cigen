//! Command inputs (#242) in `cigen hash`, `cigen explain` and `cigen replay`: the hash covers
//! the command's text, `name`, timeout and the SHA-256 of what it printed; `explain` shows the
//! digest, never the output; replay can't know a past output, so by default the job runs on
//! every commit, and `--assume-fixed-commands` treats the output as fixed.

mod support;

use sha2::{Digest, Sha256};
use support::fixture_repo::FixtureRepo;
use support::replay::{counts, report};
use support::replay_history::{IMAGE, history};

/// `cigen` that runs the commands, rather than `support::cigen()`'s stand-in output.
fn cigen() -> assert_cmd::Command {
    let mut command = support::cigen();
    command.env_remove("CIGEN_COMMAND_OUTPUTS_FILE");
    command
}

/// A repository whose test job lists `input` (a YAML flow mapping) among its inputs.
fn repo(input: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        {IMAGE}\n        \
             inputs: ['src/**', {input}]\n        steps:\n          - run: echo tested\n"
        ),
    )
    .write("src/lib.rs", "v1");
    repo.commit("initial");
    repo
}

fn hash(input: &str) -> String {
    hash_in(&repo(input))
}

fn hash_in(repo: &FixtureRepo) -> String {
    let output = cigen()
        .args(["hash", "--job", "test"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

#[test]
fn a_new_output_of_the_same_command_moves_the_hash() {
    let dir = tempfile::tempdir().unwrap();
    let value = dir.path().join("value");
    let repo = repo(&format!("{{ command: 'cat {}' }}", value.display()));
    std::fs::write(&value, "one\n").unwrap();
    let one = hash_in(&repo);
    assert_eq!(one, hash_in(&repo), "the same output");
    std::fs::write(&value, "one\n\n").unwrap();
    assert_ne!(
        one,
        hash_in(&repo),
        "a trailing newline is part of the output"
    );
    std::fs::write(&value, "two\n").unwrap();
    assert_ne!(one, hash_in(&repo), "another output");
    std::fs::write(&value, "one\n").unwrap();
    assert_eq!(one, hash_in(&repo), "back to the first output");
}

#[test]
fn the_hash_covers_the_text_name_and_timeout() {
    let base = hash("{ command: 'echo one' }");
    assert_eq!(base, hash("{ command: 'echo one' }"), "the same output");
    assert_ne!(
        base,
        hash("{ command: 'echo one', timeout: 6 }"),
        "a timeout edit"
    );
    assert_ne!(
        base,
        hash("{ command: 'echo one', name: ONE }"),
        "a name edit"
    );
    assert_ne!(
        hash("{ command: 'echo one', name: ONE }"),
        hash("{ command: 'echo one', name: TWO }"),
        "another name"
    );
    let without = FixtureRepo::new();
    without
        .write(
            "cigen.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        {IMAGE}\n        \
                 inputs: ['src/**']\n        steps:\n          - run: echo tested\n"
            ),
        )
        .write("src/lib.rs", "v1");
    without.commit("initial");
    assert_ne!(base, hash_in(&without), "adding a command input");
}

#[test]
fn a_failed_command_hashes_a_value_used_once() {
    let first = hash("{ command: 'exit 1' }");
    assert_ne!(first, hash("{ command: 'exit 1' }"));
}

#[test]
fn explain_shows_the_digest_never_the_output() {
    let repo = repo("{ command: 'echo s3cr3t-value', name: TOKENISH }");
    let output = cigen()
        .args(["explain", "test"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8(output.stdout).unwrap();
    let digest = hex::encode(Sha256::digest(b"s3cr3t-value\n"));
    assert!(
        text.contains(&format!(
            "command `echo s3cr3t-value` (exit 0, output sha256 {digest}, 13 bytes,"
        )),
        "{text}"
    );
    assert!(
        !text
            .replace("echo s3cr3t-value", "")
            .contains("s3cr3t-value"),
        "{text}"
    );
}

#[test]
fn replay_runs_a_job_with_a_command_input_unless_commands_are_assumed_fixed() {
    let marker = tempfile::tempdir().unwrap();
    let ran = marker.path().join("ran");
    let config = format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        {IMAGE}\n        \
         inputs: ['src/**', {{ command: 'touch {}; echo x' }}]\n        steps:\n          - run: echo tested\n",
        ran.display()
    );
    let repo = history(&config);
    let lower = report(repo.path(), &["--last", "3"], &[]);
    assert_eq!(counts(&lower, "test"), (3, 0), "{lower}");
    assert_eq!(lower["model"]["assume_fixed_commands"], false);
    let upper = report(
        repo.path(),
        &["--last", "3", "--assume-fixed-commands"],
        &[],
    );
    assert_eq!(counts(&upper, "test"), (1, 2), "{upper}");
    assert_eq!(upper["model"]["assume_fixed_commands"], true);
    assert!(!ran.exists(), "replay ran the command");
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
