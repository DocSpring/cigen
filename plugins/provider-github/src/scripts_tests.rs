//! The step that checks a shared script's SHA-256 and runs it, run in `sh -e` as GitHub runs a
//! step in a container: each way it can fail says why.
use super::{checked_command, shared_is_smaller};
use std::process::Command;

const SCRIPT: &str = "#!/bin/sh\necho ran the script\n";
const PATH: &str = ".github/cigen/steps/sample.sh";

/// Runs the checked step in a workspace holding `file` (when given) at [`PATH`], with `path` as
/// the step's `PATH`. Returns whether it passed, and what it printed.
fn run(file: Option<&str>, path: &str) -> (bool, String) {
    let workspace = tempfile::tempdir().unwrap();
    if let Some(file) = file {
        let full = workspace.path().join(PATH);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        std::fs::write(full, file).unwrap();
    }
    let output = Command::new("/bin/sh")
        .arg("-ec")
        .arg(checked_command("sh", PATH, SCRIPT, ""))
        .env_clear()
        .env("PATH", path)
        .env("GITHUB_WORKSPACE", workspace.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    (output.status.success(), text)
}

fn system_path() -> String {
    std::env::var("PATH").unwrap()
}

#[test]
fn the_generated_script_runs() {
    let (passed, text) = run(Some(SCRIPT), &system_path());
    assert!(passed, "{text}");
    assert!(text.contains("ran the script"), "{text}");
}

#[test]
fn an_edited_or_missing_script_fails_the_step() {
    for file in [Some("#!/bin/sh\necho edited text\n"), None] {
        let (passed, text) = run(file, &system_path());
        assert!(!passed, "{text}");
        assert!(
            text.contains("is missing or edited: run cigen generate"),
            "{text}"
        );
        assert!(!text.contains("edited text"), "{text}");
    }
}

#[test]
fn a_runner_without_a_sha256_tool_says_so() {
    // An empty PATH: no sha256sum, no shasum. `command`, `echo` and `[` are the shell's own.
    let empty = tempfile::tempdir().unwrap();
    let (passed, text) = run(Some(SCRIPT), &empty.path().display().to_string());
    assert!(!passed, "{text}");
    assert!(
        text.contains("::error::cigen: no sha256sum or shasum to check "),
        "{text}"
    );
    assert!(!text.contains("missing or edited"), "{text}");
}

#[test]
fn a_step_shares_its_script_only_when_that_is_smaller() {
    let checked = checked_command("sh", PATH, SCRIPT, "");
    assert!(!shared_is_smaller("rm -f x\n", &checked));
    let long = "echo a line of the script\n".repeat(40);
    assert!(shared_is_smaller(&long, &checked));
    // Each line counts its indentation in the workflow: many short lines cost more.
    let lines = "x\n".repeat(checked.lines().count() + 60);
    assert!(lines.len() < checked.len());
    assert!(shared_is_smaller(&lines, &checked));
}
