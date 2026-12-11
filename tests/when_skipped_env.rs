//! What a stand-in (`when_skipped:`) is told about the skip (#642): `CIGEN_SKIPPED_HASH`, the
//! job's hash, and `CIGEN_SKIPPED_PASSED_SHA`, the commit whose run passed at that hash, under the
//! planner and under `skip: in_job`. A pass marker from before #642 (the date alone) skips the job
//! exactly as before, and leaves the commit empty.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

fn fixture(skip: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: {skip}\n    jobs:\n      \
             lint:\n        inputs: ['src/**']\n        \
             when_skipped:\n          checkout: true\n          steps:\n            \
             - run: {{ name: Report, command: sh report.sh }}\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n      \
             fmt:\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Fmt, command: echo fmt }}\n"
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .write(
        "report.sh",
        "echo \"hash=[$CIGEN_SKIPPED_HASH] sha=[$CIGEN_SKIPPED_PASSED_SHA]\"\n",
    )
    .generate();
    repo
}

/// The cache entries a pass marker is saved under, by mode.
fn marker_prefix(skip: &str) -> &'static str {
    match skip {
        "planner" => "cigen/1/0/lint/",
        _ => "job-skip-Linux-X64-lint-",
    }
}

/// The hashes the cached marker directory holds a file for, and each file's text.
fn markers(sim: &Simulator, skip: &str) -> Vec<(String, String)> {
    let dir = sim.cached_copy(marker_prefix(skip), 0).unwrap();
    let mut found: Vec<(String, String)> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|entry| {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            (name, std::fs::read_to_string(&path).unwrap())
        })
        .collect();
    found.sort();
    found
}

/// The run passed: its gate under the planner, the job itself under `in_job`, which has no gate.
fn passed(report: &RunReport, skip: &str) {
    match skip {
        "planner" => green(report),
        _ => assert_eq!(report.job("lint").result, Outcome::Success, "{report}"),
    }
}

/// The stand-in's report line: its job under the planner, the job itself under `in_job`.
fn report_line(report: &RunReport, skip: &str) -> String {
    let job = match skip {
        "planner" => "cigen_skipped_lint",
        _ => "lint",
    };
    let log = &report.job(job).step("Report").log;
    log.lines()
        .find(|line| line.starts_with("hash="))
        .unwrap_or_else(|| panic!("no report line in\n{report}"))
        .to_string()
}

/// The first commit passes `lint` and records it; a change outside its inputs skips it, and the
/// stand-in reads the hash and the first commit.
fn started(skip: &str) -> (FixtureRepo, Simulator, String) {
    let repo = fixture(skip);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let report = run(&mut sim, &push(&first));
    assert_eq!(report.job("lint").result, Outcome::Success, "{report}");
    (repo, sim, first)
}

fn reads_the_hash_and_the_commit(skip: &str) {
    let (repo, mut sim, first) = started(skip);
    let marked = markers(&sim, skip);
    let [(hash, text)] = marked.as_slice() else {
        panic!("one marker: {marked:?}");
    };
    assert_eq!(hash.len(), 64, "{hash}");
    assert_eq!(text.lines().nth(1), Some(first.as_str()), "{text}");

    let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    passed(&report, skip);
    assert_eq!(
        report_line(&report, skip),
        format!("hash=[{hash}] sha=[{first}]"),
        "{report}"
    );
    if skip == "planner" {
        // Only a job with a stand-in has its marker restored; every other stays lookup-only.
        let plan: Vec<&str> = (report.job("cigen_plan").steps.iter())
            .map(|step| step.name.as_str())
            .collect();
        assert!(plan.contains(&"Read lint's pass"), "{plan:?}");
        assert!(
            !plan.iter().any(|name| name.contains("fmt's pass")),
            "{plan:?}"
        );
    }
}

#[test]
fn under_the_planner_the_stand_in_reads_the_hash_and_the_commit_that_passed() {
    reads_the_hash_and_the_commit("planner");
}

#[test]
fn in_the_job_the_stand_in_reads_the_hash_and_the_commit_that_passed() {
    reads_the_hash_and_the_commit("in_job");
}

/// A marker whose text is `text` (an earlier cigen's, or one crafted) skips the job as any
/// marker does, and the stand-in gets the hash and `sha`.
fn a_marker_reads_as(skip: &str, text: &str, sha: &str) {
    let (repo, mut sim, _) = started(skip);
    let dir = sim.cached_copy(marker_prefix(skip), 0).unwrap();
    let mut hashes = Vec::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        std::fs::write(&path, text).unwrap();
        hashes.push(path.file_name().unwrap().to_string_lossy().to_string());
    }
    let [hash] = hashes.as_slice() else {
        panic!("one marker: {hashes:?}");
    };

    let report = run(&mut sim, &push(&change(&repo, "README.md", "unrelated\n")));
    passed(&report, skip);
    let lint = report.job("lint");
    let ran = lint
        .steps
        .iter()
        .any(|step| step.name == "Lint" && step.conclusion == Outcome::Success);
    assert!(!ran, "the marker {text:?} still skips the job\n{report}");
    assert_eq!(
        report_line(&report, skip),
        format!("hash=[{hash}] sha=[{sha}]"),
        "{text:?}\n{report}"
    );
}

/// A marker an earlier cigen wrote holds the date alone: the job skips on it as before, and the
/// stand-in gets an empty commit.
const OLD_MARKER: &str = "Thu Dec 10 00:00:00 UTC 2026\n";

#[test]
fn under_the_planner_an_old_marker_skips_as_before_with_no_commit() {
    a_marker_reads_as("planner", OLD_MARKER, "");
}

#[test]
fn in_the_job_an_old_marker_skips_as_before_with_no_commit() {
    a_marker_reads_as("in_job", OLD_MARKER, "");
}

/// Second lines that aren't a commit: a substitution, upper case, a short or long hash, a
/// trailing letter that isn't hex, and a value that would add an output line.
const CRAFTED: &[&str] = &[
    "$(touch /tmp/cigen-crafted)",
    "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaax",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa x=1",
];

/// Each crafted marker skips the job and gives an empty commit, never its text; a commit of 40
/// lowercase hex digits is read as it is.
fn crafted_markers_give_an_empty_commit(skip: &str) {
    for line in CRAFTED {
        a_marker_reads_as(skip, &format!("{OLD_MARKER}{line}\n"), "");
    }
    let commit = "0123456789abcdef0123456789abcdef01234567";
    a_marker_reads_as(skip, &format!("{OLD_MARKER}{commit}\n"), commit);
}

#[test]
fn under_the_planner_a_crafted_marker_gives_an_empty_commit() {
    crafted_markers_give_an_empty_commit("planner");
}

#[test]
fn in_the_job_a_crafted_marker_gives_an_empty_commit() {
    crafted_markers_give_an_empty_commit("in_job");
}
