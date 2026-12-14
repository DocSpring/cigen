//! A workflow generated with a matrix split into parts, then a config whose Windows part cigen
//! refuses, not regenerated: the config now loads the matrix whole, so the parts the workflow's
//! planner hashes are no longer jobs of the config. Their hashes must never match the passes the
//! parts recorded. (Both parts' hashes change even with the definition digest's check turned off.)
//! A commit that changes only a local action's script, to a form strict inputs refuse, changes
//! both parts' hashes too: the action's file is an input of every part.

mod support;

use support::fixture_repo::FixtureRepo;
use support::skip::WORKFLOW;

/// `test` runs two commands with no shell on Ubuntu and Windows: PowerShell on Windows, which
/// strict inputs refuse in a part. `strict_inputs: false` sets it aside, so the matrix splits.
fn config(top: &str) -> String {
    with_step(
        top,
        "- run: { name: Run tests, command: \"echo one\\necho two\" }",
    )
}

/// `test` on Ubuntu and Windows with the one step `step`.
fn with_step(top: &str, step: &str) -> String {
    format!(
        "provider: github\n{top}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         test:\n        image: ${{{{ matrix.os }}}}\n        inputs: ['src/**']\n        \
         github:\n          strategy:\n            matrix:\n              \
         os: [ubuntu-latest, windows-latest]\n        steps:\n          {step}\n"
    )
}

/// The arguments the generated planner passes to `cigen plan --github-hashes`.
fn planner_hash_args(repo: &FixtureRepo) -> Vec<String> {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    let steps = workflow["jobs"]["cigen_plan"]["steps"]
        .as_sequence()
        .unwrap();
    let run = (steps.iter())
        .find(|step| step["id"].as_str() == Some("hashes"))
        .and_then(|step| step["run"].as_str())
        .unwrap_or_else(|| panic!("the planner hashes the jobs\n{text}"));
    let command = run
        .split_once("cigen plan ")
        .unwrap()
        .1
        .replace("\\\n", " ");
    let mut args = vec!["plan".to_string()];
    for word in command.split_whitespace() {
        args.push(word.trim_matches('\'').to_string());
    }
    args
}

/// `cigen plan --github-hashes` in `repo` with `args`: its output, or `None` if it failed.
fn hashes(repo: &FixtureRepo, args: &[String]) -> Option<String> {
    let output = support::cigen()
        .args(args)
        .current_dir(repo.path())
        .output()
        .unwrap();
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn a_part_refused_without_regenerating_never_hashes_as_it_did() {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("strict_inputs: false\n"))
        .write("src/data.txt", "one\n")
        .generate();
    let args = planner_hash_args(&repo);
    assert!(
        args.iter()
            .any(|arg| arg.starts_with("test-windows-latest#")),
        "{args:?}"
    );
    let before = hashes(&repo, &args).expect("the split config hashes its parts");
    let windows = hash_output(&repo, "test-windows-latest");
    assert!(before.contains(&format!("{windows}=")), "{before}");

    // The step as it was; only the setting that let the part through is gone.
    repo.write(".cigen/config.yml", &config(""));
    let after = hashes(&repo, &args);
    assert_ne!(after.as_deref(), Some(before.as_str()), "{after:?}");
}

/// A composite action with the one step `shell`, running `run`.
fn action(shell: &str, run: &str) -> String {
    format!(
        "name: x\nruns:\n  using: composite\n  steps:\n    - name: the step\n      \
         shell: {shell}\n      run: {run}\n"
    )
}

/// The output that holds part `part`'s hash in the plan job, `hash_<key>`.
fn hash_output(repo: &FixtureRepo, part: &str) -> String {
    let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
    support::planner_steps::plan_output(&text, "hash", part)
}

/// The lines of `output` that give the hash in `hash_output`.
fn part_lines<'a>(output: &'a str, hash_output: &str) -> Vec<&'a str> {
    let prefix = format!("{hash_output}=");
    output
        .lines()
        .filter(|line| line.starts_with(&prefix))
        .collect()
}

#[test]
fn a_commit_to_only_a_refused_parts_script_changes_each_parts_hash() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &with_step("", "- uses: ./.github/actions/x"),
    )
    .write(".github/actions/x/action.yml", &action("bash", "echo one"))
    .write("src/data.txt", "one\n")
    .generate();
    let args = planner_hash_args(&repo);
    let before = hashes(&repo, &args).expect("the split config hashes its parts");

    // Only the action changes: two commands in PowerShell, which strict inputs refuse in a part.
    repo.write(
        ".github/actions/x/action.yml",
        &action("pwsh", "|\n        echo one\n        echo two"),
    );
    let Some(after) = hashes(&repo, &args) else {
        return;
    };
    for part in ["test-ubuntu-latest", "test-windows-latest"] {
        let output = hash_output(&repo, part);
        let was = part_lines(&before, &output);
        assert!(!was.is_empty(), "{part}: {before}");
        assert_ne!(
            was,
            part_lines(&after, &output),
            "{part}\n{before}\n{after}"
        );
    }
}
