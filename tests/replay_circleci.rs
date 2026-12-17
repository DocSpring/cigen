//! `cigen replay` on a CircleCI pipeline (#884) decides each commit with the setup job's own
//! steps. Here a short history is replayed, then each commit is pushed in mockci, which runs the
//! generated setup job and continues the pipeline: at every commit, the jobs the continued
//! pipeline ran are the ones replay says ran.

mod support;

use cigen_mockci::{CircleciIntegration, Outcome, PipelineReport};
use serde_json::Value;
use std::collections::BTreeSet;
use support::fixture_repo::FixtureRepo;

const CONFIG: &str = "provider: circleci
flags:
  extra: { subject: '[extra]' }
workflows:
  ci:
    jobs:
      test:
        image: cimg/base:current
        inputs: ['src/**']
        steps:
          - run: { name: Test, command: echo test }
      package:
        image: cimg/base:current
        needs: [test]
        inputs: ['src/**', 'pkg/**']
        steps:
          - run: { name: Package, command: echo package }
      docs:
        image: cimg/base:current
        inputs: ['docs/**']
        steps:
          - run: { name: Docs, command: echo docs }
      audit:
        image: cimg/base:current
        steps:
          - run: { name: Audit, command: echo audit }
      extra:
        image: cimg/base:current
        run_if_flag: extra
        inputs: ['src/**']
        steps:
          - run: { name: Extra, command: echo extra }
";

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

/// Six commits on main, with the jobs each should run.
fn history() -> (FixtureRepo, Vec<(String, &'static [&'static str])>) {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", CONFIG)
        .write("src/main.sh", "echo v1\n")
        .write("pkg/manifest", "v1\n")
        .write("docs/index.md", "v1\n")
        .write("README.md", "hello\n")
        .generate();
    let mut commits = Vec::new();
    let mut commit = |message: &str, day: i64, runs: &'static [&'static str]| {
        commits.push((repo.commit_at(message, START + day * DAY), runs));
    };
    commit("Everything runs", 0, &["audit", "docs", "package", "test"]);
    repo.write("README.md", "hello again\n");
    commit("Outside every input", 1, &["audit"]);
    repo.write("src/main.sh", "echo v2\n");
    commit("Source changed", 2, &["audit", "package", "test"]);
    repo.write("docs/index.md", "v2\n");
    commit("Docs changed [extra]", 3, &["audit", "docs", "extra"]);
    repo.write("docs/index.md", "v1\n");
    commit("Docs back to how they were", 4, &["audit"]);
    // `test` passed with this source, but `package` needs it, so the plan keeps it.
    repo.write("pkg/manifest", "v2\n");
    commit("Package changed", 5, &["audit", "package", "test"]);
    (repo, commits)
}

/// The jobs the continued pipeline ran: not the setup job, cigen's gates or its recorders.
fn ran(report: &PipelineReport) -> BTreeSet<String> {
    assert_eq!(report.job("setup").result, Outcome::Success, "{report}");
    report
        .workflows
        .values()
        .flat_map(|run| run.jobs.values())
        .filter(|job| job.result != Outcome::Skipped)
        .map(|job| job.id.clone())
        .filter(|id| !id.starts_with("cigen_gate") && !id.starts_with("cigen_record_"))
        .collect()
}

fn names(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .expect("a list of jobs")
        .iter()
        .map(|name| name.as_str().expect("a job name").to_string())
        .collect()
}

#[test]
fn replay_decides_each_commit_as_the_pipeline_does() {
    let (repo, commits) = history();
    let output = support::cigen()
        .args([
            "replay",
            "--last",
            "6",
            "--assume-fixed-images",
            "--format",
            "json",
        ])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("a JSON report");
    assert_eq!(report["model"]["provider"], "circleci");
    assert_eq!(report["model"]["expiry_days"], 15);
    let replayed = report["commits"].as_array().expect("commits");
    assert_eq!(replayed.len(), commits.len());

    let mut sim = support::skip::simulator(&repo);
    sim.circleci_integration(CircleciIntegration::GithubApp);
    for ((sha, expected), replayed) in commits.iter().zip(replayed) {
        assert_eq!(replayed["sha"], sha.as_str());
        let expected: BTreeSet<String> = expected.iter().map(|job| job.to_string()).collect();
        assert_eq!(
            names(&replayed["ran"]),
            expected,
            "replay at {}",
            replayed["subject"]
        );
        let pipeline = sim
            .run_circleci(&support::skip::push(sha))
            .expect("run the pipeline");
        assert_eq!(
            ran(&pipeline),
            expected,
            "the pipeline at {}\n{pipeline}",
            replayed["subject"]
        );
    }
    let totals = &report["totals"];
    assert_eq!(totals["ran"], 15);
    assert_eq!(totals["skipped"], 10, "{totals}");
}

/// A job that reads a pipeline value replay can't know on a push: the hash line needs it, so
/// every job at each commit counts as ran, never as skipped, and the report says why.
#[test]
fn a_value_replay_cant_know_runs_every_job() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &CONFIG.replace(
            "command: echo docs",
            "command: echo docs << pipeline.schedule.name >>",
        ),
    )
    .write("src/main.sh", "echo v1\n")
    .write("pkg/manifest", "v1\n")
    .write("docs/index.md", "v1\n")
    .write("README.md", "hello\n")
    .generate();
    repo.commit_at("First", START);
    repo.write("README.md", "hello again\n");
    repo.commit_at("Outside every input", START + DAY);
    let output = support::cigen()
        .args([
            "replay",
            "--last",
            "2",
            "--assume-fixed-images",
            "--format",
            "json",
        ])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).expect("a JSON report");
    assert_eq!(report["totals"]["skipped"], 0, "{}", report["totals"]);
    assert_eq!(report["totals"]["ran"], 8, "{}", report["totals"]);
    let notes = report["model"]["notes"].to_string();
    assert!(
        notes.contains("at 2 commits a setup step failed or replay couldn't read it")
            && notes.contains("pipeline.schedule.name"),
        "{notes}"
    );
}
