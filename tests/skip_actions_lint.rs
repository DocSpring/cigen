//! cigen's skip actions (`.github/cigen/skip-start/action.yml` and `skip-end/action.yml`, #628)
//! pass the linters a careful project runs on its own actions, like the workflows that use them
//! (`tests/generated_workflows_lint.rs`, #584): ShellCheck on every script they run, as `sh`
//! (their `shell:`), and zizmor's pedantic audits with nothing found. actionlint reads a composite
//! action only through the workflows that use it, which `generated_workflows_lint.rs` covers.

mod support;

use serde_json::Value as Json;
use std::path::PathBuf;
use std::process::Command;

/// The folder holding pinned `tool`, fetched first if needed; `None` where `scripts/tool` has no
/// build for this machine.
fn pinned(tool: &str) -> Option<PathBuf> {
    let output = Command::new("sh")
        .arg(support::repo_root().join("scripts/tool"))
        .args(["path", tool])
        .output()
        .expect("run scripts/tool");
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() && stderr.contains("no pinned") {
        eprintln!("skipping: {stderr}");
        return None;
    }
    assert!(
        output.status.success(),
        "scripts/tool path {tool}: {stderr}"
    );
    Some(PathBuf::from(
        String::from_utf8(output.stdout).unwrap().trim(),
    ))
}

/// Every fixture's skip actions: the files, which are the same in each.
fn actions() -> Vec<PathBuf> {
    let root = support::repo_root().join("integration_tests");
    let mut found = Vec::new();
    for fixture in std::fs::read_dir(&root).unwrap() {
        for name in ["skip-start", "skip-end"] {
            let path = fixture
                .as_ref()
                .unwrap()
                .path()
                .join(".github/cigen")
                .join(name)
                .join("action.yml");
            if path.is_file() {
                found.push(path);
            }
        }
    }
    found.sort();
    assert!(
        found
            .iter()
            .any(|path| path.ends_with("skip-start/action.yml")),
        "no fixture has skip-start"
    );
    assert!(
        found
            .iter()
            .any(|path| path.ends_with("skip-end/action.yml")),
        "no fixture has skip-end"
    );
    found
}

#[test]
fn shellcheck_finds_nothing_in_the_skip_actions_scripts() {
    let Some(shellcheck) = pinned("shellcheck") else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let mut problems = Vec::new();
    for path in actions() {
        let action: serde_yaml::Value =
            serde_yaml::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        for (index, step) in action["runs"]["steps"]
            .as_sequence()
            .unwrap()
            .iter()
            .enumerate()
        {
            let Some(script) = step["run"].as_str() else {
                continue;
            };
            assert_eq!(
                step["shell"].as_str(),
                Some("sh"),
                "{}: {step:?}",
                path.display()
            );
            // An expression in a script would be pasted into it: zizmor's template injection.
            assert!(!script.contains("${{"), "{}: {script}", path.display());
            let file = dir.path().join(format!("step-{index}.sh"));
            std::fs::write(&file, script).unwrap();
            let output = Command::new(shellcheck.join("shellcheck"))
                .args(["-s", "sh", "-f", "gcc"])
                .arg(&file)
                .output()
                .unwrap();
            if !output.status.success() {
                problems.push(format!(
                    "{} step {index}:\n{}{}",
                    path.display(),
                    String::from_utf8_lossy(&output.stdout),
                    String::from_utf8_lossy(&output.stderr)
                ));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn zizmor_finds_nothing_in_the_skip_actions() {
    let Some(zizmor) = pinned("zizmor") else {
        return;
    };
    let mut problems = Vec::new();
    for path in actions() {
        let output = Command::new(zizmor.join("zizmor"))
            .args([
                "--offline",
                "--no-config",
                "--persona",
                "pedantic",
                "--format",
                "json",
            ])
            .arg(&path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let findings: Vec<Json> = serde_json::from_str(stdout.trim()).unwrap_or_else(|_| {
            panic!(
                "{}: zizmor gave no JSON: {stdout}{}",
                path.display(),
                String::from_utf8_lossy(&output.stderr)
            )
        });
        for finding in findings {
            problems.push(format!(
                "{}: {} {}",
                path.display(),
                finding["ident"],
                finding["desc"]
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
