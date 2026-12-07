//! `cigen analyze` as an agent drives it: the JSON contract (a snapshot, refreshed with
//! `CIGEN_UPDATE_GOLDEN=1`), the baseline that hides accepted findings, `--fail-on-new`, and
//! `--fix-safe`, which applies only high-confidence edits that keep assurance.

mod support;

use serde_json::Value;
use std::path::Path;

const WORKFLOW: &str = "name: CI\non: [push, pull_request]\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n        with:\n          fetch-depth: 0\n      - uses: actions/setup-node@v4\n      - run: npm ci && npm test\n";

fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    std::fs::write(dir.path().join(".github/workflows/ci.yml"), WORKFLOW).unwrap();
    std::fs::write(dir.path().join("package-lock.json"), "{}").unwrap();
    dir
}

fn cigen(root: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .arg("analyze")
        .args(args)
        .arg("--base-dir")
        .arg(root)
        .env("CIGEN_ACTION_REFS_FILE", "file:///nonexistent-so-pins-fail")
        .output()
        .unwrap()
}

fn report(root: &Path, args: &[&str]) -> Value {
    let output = cigen(root, &[args, &["--format", "json"]].concat());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn the_json_report_matches_its_snapshot() {
    let dir = repo();
    let output = cigen(dir.path(), &["--format", "json"]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = redact(&String::from_utf8(output.stdout).unwrap());
    let golden = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/analyze_report.json");
    if std::env::var_os("CIGEN_UPDATE_GOLDEN").is_some() {
        std::fs::create_dir_all(golden.parent().unwrap()).unwrap();
        std::fs::write(&golden, &text).unwrap();
    }
    let expected =
        std::fs::read_to_string(&golden).expect("run with CIGEN_UPDATE_GOLDEN=1 to write it");
    assert_eq!(
        text, expected,
        "the JSON contract changed: bump analyze::SCHEMA if an agent would notice"
    );
}

/// The report's exact bytes, with the version and rule prose replaced: the contract is the
/// shape, the order and the edits, and rule prose changes without touching it. Pretty JSON
/// puts each string on one line, so a line's key says what it holds.
fn redact(report: &str) -> String {
    let mut out = String::new();
    let mut in_references = false;
    for line in report.lines() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        let comma = if trimmed.ends_with(',') { "," } else { "" };
        if in_references {
            in_references = !trimmed.starts_with(']');
            if !in_references {
                out.push_str(&format!("{indent}\"references\": \"<text>\"{comma}\n"));
            }
            continue;
        }
        let key = trimmed
            .strip_prefix('"')
            .and_then(|rest| rest.split_once("\": "))
            .map(|(key, _)| key);
        match key {
            Some("references") if trimmed.ends_with('[') => in_references = true,
            Some(key @ ("cigen" | "title" | "why" | "prompt" | "text" | "references"))
                if key != "cigen" || indent.len() == 2 =>
            {
                let placeholder = if key == "cigen" {
                    "<version>"
                } else {
                    "<text>"
                };
                out.push_str(&format!("{indent}\"{key}\": \"{placeholder}\"{comma}\n"));
            }
            _ => out.push_str(&format!("{line}\n")),
        }
    }
    out
}

#[test]
fn a_baseline_hides_accepted_findings_and_fail_on_new_says_so() {
    let dir = repo();
    assert!(!cigen(dir.path(), &["--fail-on-new"]).status.success());
    let output = cigen(dir.path(), &["--write-baseline"]);
    assert!(output.status.success(), "{output:?}");
    assert!(dir.path().join(".cigen/analyze-baseline.yml").exists());
    let after = report(dir.path(), &[]);
    let findings = after["findings"].as_array().unwrap();
    assert!(!findings.is_empty());
    assert!(
        findings.iter().all(|finding| finding["new"] == false),
        "{after:#}"
    );
    assert!(cigen(dir.path(), &["--fail-on-new"]).status.success());
    // A new problem shows as new, and fails again.
    let more = WORKFLOW.replace(
        "  test:\n",
        "  lint:\n    runs-on: ubuntu-latest\n    steps:\n      - run: make lint\n  test:\n",
    );
    std::fs::write(dir.path().join(".github/workflows/ci.yml"), more).unwrap();
    let after = report(dir.path(), &[]);
    let new: Vec<(&str, &str)> = after["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["new"] == true)
        .map(|finding| {
            let job = finding["evidence"][0]["job"].as_str().unwrap();
            (finding["rule"].as_str().unwrap(), job)
        })
        .collect();
    assert_eq!(new, [("job-timeout", "lint")]);
    assert!(!cigen(dir.path(), &["--fail-on-new"]).status.success());
}

#[test]
fn fix_safe_applies_only_high_confidence_edits_that_keep_assurance() {
    let dir = repo();
    // pin-actions is high confidence too, but its pins can't resolve here: leave it out.
    for rule in [
        "pr-concurrency-cancel",
        "setup-cache",
        "job-timeout",
        "checkout-depth",
    ] {
        let output = cigen(dir.path(), &["--rule", rule, "--fix-safe"]);
        assert!(
            output.status.success(),
            "{rule}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let text = std::fs::read_to_string(dir.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(text.contains("concurrency:\n  group:"), "{text}");
    // Low confidence: a person or an agent judges these.
    assert!(!text.contains("cache: npm"), "{text}");
    assert!(!text.contains("timeout-minutes"), "{text}");
    assert!(text.contains("fetch-depth: 0"), "{text}");
}
