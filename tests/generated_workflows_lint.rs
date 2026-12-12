//! Every workflow cigen generates passes the linters a careful project already runs on its own
//! workflows (#584): actionlint with ShellCheck, and zizmor's `template-injection`. A project
//! whose lint jobs were clean must stay clean when it adopts cigen. Each committed fixture's
//! workflows are linted with the versions `scripts/tool` pins.
//!
//! - **actionlint** fails on any finding but one: released actionlint (1.7.12) doesn't know a
//!   service container's `command` and `entrypoint`, which GitHub runs and the services module
//!   writes. Its fix (rhysd/actionlint PR 645) is merged but not yet released, so that one
//!   message is allowed, exactly, until a release has it.
//! - **zizmor** fails on any `template-injection`: a `${{ }}` pasted into a `run:` script rather
//!   than read through the step's `env`. Its other findings (a workflow with no `permissions:`,
//!   an image by tag) judge what the fixture's own config chose, not what cigen wrote.
//!
//! A fixture's workflow may call a reusable workflow of the project's own that isn't committed
//! with the fixture (`uses: ./.github/workflows/x.yml`): a stand-in with no inputs takes its
//! place, so actionlint can read the call.
//!
//! cigen's skip actions (`.github/cigen/skip-start` and `skip-end`, #628) are copied with the
//! workflows: actionlint checks each `uses:` of them against the action's inputs, and zizmor
//! audits the actions themselves. `tests/skip_actions_lint.rs` runs ShellCheck on their scripts.

mod support;

use regex::Regex;
use serde_json::Value as Json;
use std::path::PathBuf;
use std::process::Command;

/// The one actionlint message allowed: a service key GitHub runs that released actionlint
/// doesn't know yet.
const SERVICE_KEYS: &str =
    r#"^unexpected key "(command|entrypoint)" for "services" section\. expected one of "#;

/// The folder holding pinned `tool`, fetched first if needed; `None` where `scripts/tool` has no
/// build for this machine (Windows).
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

/// Each committed fixture's workflows, copied into a repository of their own (actionlint finds
/// the project's root by its `.git`) with a stand-in for each local reusable workflow they call
/// that the fixture doesn't have.
fn fixtures() -> Vec<(String, tempfile::TempDir)> {
    let root = support::repo_root().join("integration_tests");
    let calls = Regex::new(r"uses: \./\.github/workflows/([A-Za-z0-9_.-]+\.ya?ml)").unwrap();
    let mut found = Vec::new();
    let mut fixtures: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    fixtures.sort();
    for fixture in fixtures {
        let Ok(files) = std::fs::read_dir(fixture.join(".github/workflows")) else {
            continue;
        };
        let repo = tempfile::tempdir().unwrap();
        let workflows = repo.path().join(".github/workflows");
        std::fs::create_dir_all(&workflows).unwrap();
        std::fs::create_dir(repo.path().join(".git")).unwrap();
        let mut called = Vec::new();
        for file in files {
            let path = file.unwrap().path();
            let text = std::fs::read_to_string(&path).unwrap();
            called.extend(calls.captures_iter(&text).map(|c| c[1].to_string()));
            std::fs::write(workflows.join(path.file_name().unwrap()), text).unwrap();
        }
        for name in called {
            let path = workflows.join(&name);
            if !path.exists() {
                std::fs::write(
                    path,
                    "on: workflow_call\njobs:\n  run:\n    runs-on: ubuntu-latest\n    steps:\n      - run: echo stand-in\n",
                )
                .unwrap();
            }
        }
        copy_dir(
            &fixture.join(".github/cigen"),
            &repo.path().join(".github/cigen"),
        );
        let name = fixture.file_name().unwrap().to_string_lossy().to_string();
        found.push((name, repo));
    }
    assert!(!found.is_empty(), "no fixture has workflows");
    found
}

/// Copies `from` into `to`, if it exists.
fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    let Ok(entries) = std::fs::read_dir(from) else {
        return;
    };
    std::fs::create_dir_all(to).unwrap();
    for entry in entries {
        let path = entry.unwrap().path();
        let target = to.join(path.file_name().unwrap());
        if path.is_dir() {
            copy_dir(&path, &target);
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

#[test]
fn actionlint_with_shellcheck_finds_nothing() {
    let (Some(actionlint), Some(shellcheck)) = (pinned("actionlint"), pinned("shellcheck")) else {
        return;
    };
    let path = std::env::join_paths(std::iter::once(shellcheck).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    let allowed = Regex::new(SERVICE_KEYS).unwrap();
    let mut problems = Vec::new();
    for (fixture, repo) in fixtures() {
        let output = Command::new(actionlint.join("actionlint"))
            .args(["-format", "{{json .}}", "-shellcheck", "shellcheck"])
            .current_dir(repo.path())
            .env("PATH", &path)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let findings: Vec<Json> = serde_json::from_str(stdout.trim()).unwrap_or_else(|_| {
            panic!(
                "{fixture}: actionlint gave no JSON: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        for finding in findings {
            let message = finding["message"].as_str().unwrap_or_default();
            if finding["kind"] == "syntax-check" && allowed.is_match(message) {
                continue;
            }
            problems.push(format!(
                "{fixture}/{}:{}: {message} [{}]",
                finding["filepath"].as_str().unwrap_or_default(),
                finding["line"],
                finding["kind"].as_str().unwrap_or_default()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

#[test]
fn zizmor_finds_no_template_injection() {
    let Some(zizmor) = pinned("zizmor") else {
        return;
    };
    let mut problems = Vec::new();
    for (fixture, repo) in fixtures() {
        let output = Command::new(zizmor.join("zizmor"))
            // `pedantic`: every `${{ }}` cigen pastes into a script, not only those an attacker
            // can set, such as `github.repository_id` (#584's follow-up).
            .args(["--offline", "--no-config", "--persona", "pedantic", "--format", "json"])
            // The repository, so its local actions (cigen's skip actions) are audited too.
            .arg(repo.path())
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let findings: Vec<Json> = serde_json::from_str(stdout.trim()).unwrap_or_else(|_| {
            panic!(
                "{fixture}: zizmor gave no JSON: {stdout}{}",
                String::from_utf8_lossy(&output.stderr)
            )
        });
        for finding in findings
            .iter()
            .filter(|f| f["ident"] == "template-injection")
        {
            let location = &finding["locations"][0]["concrete"]["location"]["start_point"];
            problems.push(format!(
                "{fixture}: {} at line {}: {}",
                finding["ident"],
                location["row"].as_u64().map_or(0, |row| row + 1),
                finding["locations"][0]["concrete"]["feature"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
            ));
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// The allowance matches the service-key message, and no other syntax error.
#[test]
fn only_the_service_keys_message_is_allowed() {
    let allowed = Regex::new(SERVICE_KEYS).unwrap();
    assert!(allowed.is_match(
        r#"unexpected key "command" for "services" section. expected one of "credentials", "env""#
    ));
    assert!(allowed.is_match(
        r#"unexpected key "entrypoint" for "services" section. expected one of "credentials""#
    ));
    assert!(!allowed.is_match(
        r#"unexpected key "network" for "services" section. expected one of "credentials""#
    ));
    assert!(
        !allowed.is_match(r#"unexpected key "command" for "job" section. expected one of "steps""#)
    );
}
