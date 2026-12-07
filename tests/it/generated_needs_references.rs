//! GitHub's `needs` context holds only the jobs a job lists in its own `needs`: a reference to
//! any other job reads nothing, so a condition built on it is quietly false (the planner's
//! clause for a planned job's `skip` once read a `cigen_plan` the job didn't need, and the job
//! never ran when that job skipped). Every generated workflow, the golden fixtures' and cigen's
//! own, may refer only to its jobs' own needs, in any of GitHub's three spellings. actionlint
//! checks the same property.

use crate::support;

use regex::Regex;
use serde_yaml::Value;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Every generated GitHub workflow: under each fixture's `.github/workflows`, and cigen's own.
fn workflows() -> Vec<PathBuf> {
    let root = support::repo_root();
    let mut files: Vec<PathBuf> = WalkDir::new(root.join("integration_tests"))
        .into_iter()
        .chain(WalkDir::new(root.join(".github/workflows")))
        .filter_map(Result::ok)
        .map(|entry| entry.into_path())
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "yml")
                && path
                    .parent()
                    .is_some_and(|dir| dir.ends_with(".github/workflows"))
        })
        .collect();
    files.sort();
    files
}

/// Every string in `value`, keys included.
fn strings<'v>(value: &'v Value, out: &mut Vec<&'v str>) {
    match value {
        Value::String(text) => out.push(text),
        Value::Sequence(items) => items.iter().for_each(|item| strings(item, out)),
        Value::Mapping(map) => map.iter().for_each(|(key, value)| {
            strings(key, out);
            strings(value, out);
        }),
        Value::Tagged(tagged) => strings(&tagged.value, out),
        _ => {}
    }
}

fn own_needs(job: &Value) -> BTreeSet<String> {
    match job.get("needs") {
        Some(Value::String(need)) => BTreeSet::from([need.clone()]),
        Some(Value::Sequence(needs)) => needs
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect(),
        _ => BTreeSet::new(),
    }
}

/// `job: needs.<other>` for every reference to a job `job` doesn't need.
fn stray_references(path: &Path) -> Vec<String> {
    // `needs.x`, `needs['x']` and `needs["x"]`, GitHub's three ways to name a job in `needs`.
    let reference = Regex::new(
        r#"(?:^|[^\w.-])needs(?:\.([A-Za-z_][\w-]*)|\[\s*'([^']+)'\s*\]|\[\s*"([^"]+)"\s*\])"#,
    )
    .unwrap();
    let text = fs::read_to_string(path).unwrap();
    let workflow: Value = serde_yaml::from_str(&text).unwrap();
    let Some(Value::Mapping(jobs)) = workflow.get("jobs") else {
        return Vec::new();
    };
    let mut stray = Vec::new();
    for (id, job) in jobs {
        let needs = own_needs(job);
        let mut texts = Vec::new();
        strings(job, &mut texts);
        for text in texts {
            for capture in reference.captures_iter(text) {
                let need = (1..=3)
                    .find_map(|group| capture.get(group))
                    .map_or("", |need| need.as_str());
                if !needs.contains(need) {
                    stray.push(format!("{}: needs.{need}", id.as_str().unwrap_or("?")));
                }
            }
        }
    }
    stray.sort();
    stray.dedup();
    stray
}

#[test]
fn generated_jobs_refer_only_to_their_own_needs() {
    let files = workflows();
    assert!(
        files
            .iter()
            .any(|path| path.ends_with("github_planner/.github/workflows/ci.yml")),
        "the planner fixture's workflow wasn't found: {files:?}"
    );
    let mut failures = Vec::new();
    for path in &files {
        for stray in stray_references(path) {
            failures.push(format!("{}: {stray}", path.display()));
        }
    }
    assert!(
        failures.is_empty(),
        "jobs refer to jobs they don't need:\n{}",
        failures.join("\n")
    );
}

#[test]
fn the_check_finds_a_reference_to_a_job_not_needed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ci.yml");
    fs::write(
        &path,
        "jobs:\n  a:\n    runs-on: x\n  b:\n    needs: [a]\n    \
         if: ${{ needs.a.result == 'success' || needs.cigen_plan.outputs.plan_a == 'skip' }}\n    \
         runs-on: x\n",
    )
    .unwrap();
    assert_eq!(stray_references(&path), ["b: needs.cigen_plan"]);
}

#[test]
fn the_check_reads_every_way_to_name_a_need() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ci.yml");
    fs::write(
        &path,
        "jobs:\n  a:\n    runs-on: x\n  b:\n    needs: a\n    runs-on: x\n    \
         if: ${{ needs['c'].result == 'success' && needs[\"d\"].result == 'success' && needs.a.result }}\n",
    )
    .unwrap();
    assert_eq!(stray_references(&path), ["b: needs.c", "b: needs.d"]);
}
