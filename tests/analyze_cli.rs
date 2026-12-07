//! `cigen analyze` against hostile and awkward repositories, and the flags that narrow or record
//! what it reports: ids that survive an inserted step, `--path`, `--finding`, the baseline's
//! `--prune`, `--fail-on-new` with an unreadable file, and `--fix` that applies what it can.

mod support;

use serde_json::Value;
use std::path::Path;

const WORKFLOW: &str = "on: push\njobs:\n  test:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/checkout@v4\n      - uses: actions/setup-node@v4\n      - run: npm ci\n";

fn repo(files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        let path = dir.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn run(root: &Path, args: &[&str]) -> std::process::Output {
    support::cigen()
        .arg("analyze")
        .args(args)
        .arg("--base-dir")
        .arg(root)
        .env("CIGEN_ACTION_REFS_FILE", "file:///nonexistent-so-pins-fail")
        .output()
        .unwrap()
}

fn json(root: &Path, args: &[&str]) -> Value {
    let output = run(root, &[args, &["--format", "json"]].concat());
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

fn ids(report: &Value, rule: &str) -> Vec<String> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|finding| finding["rule"] == rule)
        .map(|finding| finding["id"].as_str().unwrap().to_string())
        .collect()
}

fn unreadable(report: &Value) -> Vec<String> {
    report["unreadable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["file"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn a_file_name_never_reaches_the_verify_command() {
    let dir = repo(&[(".github/workflows/a b'$(touch pwned)`x`.yml", WORKFLOW)]);
    let report = json(dir.path(), &[]);
    let findings = report["findings"].as_array().unwrap();
    assert!(!findings.is_empty());
    for finding in findings {
        let id = finding["id"].as_str().unwrap();
        let (rule, hash) = id.split_once(':').unwrap();
        assert_eq!(finding["rule"], rule);
        assert!(
            hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()),
            "{id}"
        );
        let verify = &finding["verify"][0];
        assert_eq!(
            verify["args"],
            serde_json::json!(["cigen", "analyze", "--finding", id])
        );
        assert_eq!(verify["command"], format!("cigen analyze --finding {id}"));
    }
}

#[test]
fn a_job_id_github_would_refuse_makes_the_file_unreadable() {
    let text = WORKFLOW.replace("  test:", "  \"x; touch pwned\":");
    let dir = repo(&[(".github/workflows/ci.yml", &text)]);
    let report = json(dir.path(), &[]);
    assert_eq!(unreadable(&report), [".github/workflows/ci.yml"]);
    assert_eq!(report["findings"], Value::Array(Vec::new()));
}

#[test]
fn a_non_utf8_file_is_unreadable_and_fail_on_new_fails() {
    let dir = repo(&[]);
    std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    std::fs::write(
        dir.path().join(".github/workflows/ci.yml"),
        b"on: push\n\xff\n",
    )
    .unwrap();
    assert_eq!(
        unreadable(&json(dir.path(), &[])),
        [".github/workflows/ci.yml"]
    );
    let output = run(dir.path(), &["--fail-on-new"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("couldn't read .github/workflows/ci.yml")
    );
}

#[cfg(unix)]
#[test]
fn a_symlinked_workflow_is_unreadable_and_never_written() {
    let outside = repo(&[("ci.yml", WORKFLOW)]);
    let dir = repo(&[("package-lock.json", "{}")]);
    std::fs::create_dir_all(dir.path().join(".github/workflows")).unwrap();
    std::os::unix::fs::symlink(
        outside.path().join("ci.yml"),
        dir.path().join(".github/workflows/ci.yml"),
    )
    .unwrap();
    let report = json(dir.path(), &[]);
    assert_eq!(unreadable(&report), [".github/workflows/ci.yml"]);
    assert!(
        !run(dir.path(), &["--fix-safe"]).status.success()
            || report["findings"].as_array().unwrap().is_empty()
    );
    assert_eq!(
        std::fs::read_to_string(outside.path().join("ci.yml")).unwrap(),
        WORKFLOW
    );
}

#[test]
fn an_empty_repository_says_there_is_nothing_to_analyze() {
    let dir = repo(&[]);
    let output = run(dir.path(), &[]);
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "No workflow files in .github/workflows: nothing to analyze.\n"
    );
}

#[test]
fn ids_survive_a_step_inserted_above() {
    let dir = repo(&[
        (".github/workflows/ci.yml", WORKFLOW),
        ("package-lock.json", "{}"),
    ]);
    let before = json(dir.path(), &[]);
    let moved = WORKFLOW.replace(
        "      - uses: actions/checkout@v4\n",
        "      - run: echo hello\n      - uses: actions/checkout@v4\n",
    );
    std::fs::write(dir.path().join(".github/workflows/ci.yml"), moved).unwrap();
    let after = json(dir.path(), &[]);
    for rule in ["pin-actions", "setup-cache"] {
        assert!(!ids(&before, rule).is_empty(), "{rule}");
        assert_eq!(ids(&before, rule), ids(&after, rule), "{rule}");
    }
}

#[test]
fn path_and_finding_narrow_the_report() {
    let dir = repo(&[
        (".github/workflows/a.yml", WORKFLOW),
        (".github/workflows/b.yml", WORKFLOW),
    ]);
    let all = json(dir.path(), &["--rule", "pin-actions"]);
    assert_eq!(ids(&all, "pin-actions").len(), 4);
    for spelling in [".github/workflows/a.yml", "./.github/workflows/a.yml"] {
        let one = json(dir.path(), &["--rule", "pin-actions", "--path", spelling]);
        let files: Vec<&str> = one["findings"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["evidence"][0]["file"].as_str().unwrap())
            .collect();
        assert_eq!(files, [".github/workflows/a.yml"; 2], "{spelling}");
    }
    let output = run(dir.path(), &["--path", ".github/workflows/c.yml"]);
    assert!(!output.status.success());
    let first = ids(&all, "pin-actions")[0].clone();
    assert_eq!(
        ids(&json(dir.path(), &["--finding", &first]), "pin-actions"),
        [first]
    );
}

#[test]
fn the_text_report_hides_accepted_findings() {
    let dir = repo(&[(".github/workflows/ci.yml", WORKFLOW)]);
    assert!(String::from_utf8_lossy(&run(dir.path(), &[]).stdout).contains("new findings"));
    assert!(run(dir.path(), &["--write-baseline"]).status.success());
    let text = String::from_utf8(run(dir.path(), &[]).stdout).unwrap();
    assert!(text.starts_with("No new findings"), "{text}");
    assert!(!text.contains("pin-actions"), "{text}");
}

#[test]
fn prune_drops_only_entries_of_the_rules_that_ran() {
    let dir = repo(&[(".github/workflows/ci.yml", WORKFLOW)]);
    assert!(run(dir.path(), &["--write-baseline"]).status.success());
    let baseline = dir.path().join(".cigen/analyze-baseline.yml");
    let all = std::fs::read_to_string(&baseline).unwrap();
    assert!(
        all.contains("pin-actions:") && all.contains("job-timeout:"),
        "{all}"
    );
    // Both problems go away; only pin-actions runs, so only its entries go.
    let fixed = WORKFLOW
        .replace("@v4", "@0123456789abcdef0123456789abcdef01234567")
        .replace("    steps:", "    timeout-minutes: 10\n    steps:");
    std::fs::write(dir.path().join(".github/workflows/ci.yml"), fixed).unwrap();
    assert!(
        run(
            dir.path(),
            &["--write-baseline", "--prune", "--rule", "pin-actions"]
        )
        .status
        .success()
    );
    let pruned = std::fs::read_to_string(&baseline).unwrap();
    assert!(!pruned.contains("pin-actions:"), "{pruned}");
    assert!(pruned.contains("job-timeout:"), "{pruned}");
    // Without --prune nothing goes; with --path it's refused, since other files weren't checked.
    assert!(run(dir.path(), &["--write-baseline"]).status.success());
    assert!(
        std::fs::read_to_string(&baseline)
            .unwrap()
            .contains("job-timeout:")
    );
    assert!(
        !run(
            dir.path(),
            &[
                "--write-baseline",
                "--prune",
                "--path",
                ".github/workflows/ci.yml"
            ]
        )
        .status
        .success()
    );
}

#[test]
fn fix_applies_what_it_can_and_reports_the_rest() {
    let dir = repo(&[
        (".github/workflows/ci.yml", WORKFLOW),
        ("package-lock.json", "{}"),
    ]);
    let report = json(dir.path(), &[]);
    let cache = ids(&report, "setup-cache").remove(0);
    let pin = ids(&report, "pin-actions").remove(0);
    // The pin can't resolve here, so it fails; the cache edit still lands.
    let output = run(dir.path(), &["--fix", &cache, "--fix", &pin]);
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains(&format!("Not fixed: {pin}")));
    let text = std::fs::read_to_string(dir.path().join(".github/workflows/ci.yml")).unwrap();
    assert!(text.contains("cache: npm"), "{text}");
    assert!(text.contains("actions/checkout@v4"), "{text}");
}
