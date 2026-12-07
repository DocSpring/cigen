//! Every rule's fixtures (`analyze/rules/<id>/fires/<case>/` and `quiet/<case>/`): a `fires`
//! case reports exactly the findings its `expected.txt` lists, `cigen analyze --fix` applies
//! each finding's edits, and the rule no longer fires there; a `quiet` case reports nothing. A
//! rule whose `fires` is negated must miss its fires cases, so fixtures that can't tell the rule
//! from its opposite fail here.

mod support;

use cigen::analyze::{Options, analyze_rules, rule};
use serde_json::Value;
use std::path::{Path, PathBuf};

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn rules_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("analyze/rules")
}

/// The case's files in a fresh directory outside git, without `expected.txt`.
fn copy(case: &Path) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for entry in walkdir::WalkDir::new(case) {
        let entry = entry.unwrap();
        let relative = entry.path().strip_prefix(case).unwrap();
        if entry.file_type().is_file() && relative != Path::new("expected.txt") {
            let target = dir.path().join(relative);
            std::fs::create_dir_all(target.parent().unwrap()).unwrap();
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
    dir
}

fn cases(rule: &str, kind: &str) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(rules_dir().join(rule).join(kind))
        .map(|entries| entries.map(|entry| entry.unwrap().path()).collect())
        .unwrap_or_default();
    found.sort();
    found
}

fn analyze(root: &Path, rule: &str) -> Vec<Value> {
    let output = support::cigen()
        .args(["analyze", "--rule", rule, "--format", "json", "--base-dir"])
        .arg(root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    report["findings"].as_array().unwrap().clone()
}

fn ids(findings: &[Value]) -> Vec<String> {
    findings
        .iter()
        .map(|finding| finding["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn every_rule_fires_where_it_should_and_its_edits_fix_it() {
    let refs = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(refs.path(), format!("{{\"*\": \"{SHA}\"}}")).unwrap();
    let refs_url = format!("file://{}", refs.path().display());
    for rule in rule::all().unwrap() {
        let fires = cases(&rule.id, "fires");
        assert!(!fires.is_empty(), "rule {} has no fires/ case", rule.id);
        assert!(
            !cases(&rule.id, "quiet").is_empty(),
            "rule {} has no quiet/ case",
            rule.id
        );
        for case in fires {
            let expected: Vec<String> = std::fs::read_to_string(case.join("expected.txt"))
                .unwrap_or_else(|_| panic!("{} has no expected.txt", case.display()))
                .lines()
                .map(String::from)
                .collect();
            let dir = copy(&case);
            let findings = analyze(dir.path(), &rule.id);
            assert_eq!(ids(&findings), expected, "{}", case.display());
            let fixable: Vec<String> = findings
                .iter()
                .filter(|finding| !finding["edits"].as_array().unwrap().is_empty())
                .map(|finding| finding["id"].as_str().unwrap().to_string())
                .collect();
            for id in &fixable {
                let output = support::cigen()
                    .args(["analyze", "--fix", id, "--base-dir"])
                    .arg(dir.path())
                    .env("CIGEN_ACTION_REFS_FILE", &refs_url)
                    .output()
                    .unwrap();
                assert!(
                    output.status.success(),
                    "{id}: {}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            let left = ids(&analyze(dir.path(), &rule.id));
            for id in &fixable {
                assert!(
                    !left.contains(id),
                    "{id} still fires after --fix in {}",
                    case.display()
                );
            }
            for file in walkdir::WalkDir::new(dir.path())
                .into_iter()
                .map(Result::unwrap)
            {
                if file
                    .path()
                    .extension()
                    .is_some_and(|extension| extension == "yml")
                {
                    let text = std::fs::read_to_string(file.path()).unwrap();
                    serde_yaml::from_str::<serde_yaml::Value>(&text).unwrap_or_else(|error| {
                        panic!("{}: {error}\n{text}", file.path().display())
                    });
                }
            }
        }
        for case in cases(&rule.id, "quiet") {
            let dir = copy(&case);
            assert_eq!(
                ids(&analyze(dir.path(), &rule.id)),
                Vec::<String>::new(),
                "{}",
                case.display()
            );
        }
    }
}

#[test]
fn a_negated_rule_misses_its_fires_cases() {
    for rule in rule::all().unwrap() {
        let mut negated = rule.clone();
        negated.fires = format!("!({})", rule.fires);
        for case in cases(&rule.id, "fires") {
            let expected = std::fs::read_to_string(case.join("expected.txt")).unwrap();
            let dir = copy(&case);
            let report = analyze_rules(
                vec![negated.clone()],
                &Options {
                    root: dir.path().to_path_buf(),
                    rules: Vec::new(),
                    path: None,
                    baseline: None,
                },
            )
            .unwrap();
            for finding in &report.findings {
                assert!(
                    !expected.lines().any(|id| id == finding.id),
                    "{}: negated rule still finds {}",
                    case.display(),
                    finding.id
                );
            }
        }
    }
}
