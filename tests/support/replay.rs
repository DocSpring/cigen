//! Running `cigen replay --format json` in a fixture repository.

use serde_json::Value;
use std::path::Path;

/// The JSON report of `cigen replay <args>` in `repo`, with `env` set. Panics if it fails.
pub fn report(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> Value {
    let output = run(repo, args, env);
    assert!(
        output.status.success(),
        "cigen replay failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("replay prints JSON")
}

/// `cigen replay <args> --format json` in `repo`, however it ends.
pub fn run(repo: &Path, args: &[&str], env: &[(&str, &str)]) -> std::process::Output {
    let mut command = super::cigen();
    command
        .arg("replay")
        .args(args)
        .args(["--format", "json"])
        .current_dir(repo);
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().expect("run cigen replay")
}

/// The message of the one error a failed `cigen replay --format json` printed on stdout.
pub fn error_message(output: &std::process::Output) -> String {
    assert!(!output.status.success(), "cigen replay succeeded");
    let failure: Value =
        serde_json::from_slice(&output.stdout).expect("replay prints its errors as JSON");
    failure["errors"][0]["message"]
        .as_str()
        .expect("an error message")
        .to_string()
}

/// `(ran, skipped)` for `job`.
pub fn counts(report: &Value, job: &str) -> (u64, u64) {
    let job = &report["jobs"][job];
    (
        job["ran"].as_u64().expect("ran"),
        job["skipped"].as_u64().expect("skipped"),
    )
}

/// The report's notes, as one string to search.
pub fn notes(report: &Value) -> String {
    report["model"]["notes"].to_string()
}
