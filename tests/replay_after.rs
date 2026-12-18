//! `cigen replay` follows the planner's closure: under `skip: planner` a passed job runs when a
//! job that needs it runs (a skipped job gets no runner), except a job in that job's `after`,
//! which may skip while it runs. The report says which, so the skips `after` adds show up.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

const DAY: i64 = 86_400;
const START: i64 = 1_767_225_600; // 2026-01-01

fn config(skip: &str, build_deps: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      shard:\n        image: ubuntu-latest\n        \
         inputs: ['tests/**']\n        steps:\n          - run: ./tests/run.sh\n      e2e:\n        \
         image: ubuntu-latest\n        inputs: ['e2e/**']\n        steps:\n          - run: ./e2e/run.sh\n      \
         build:\n        image: ubuntu-latest\n{build_deps}        inputs: ['frontend/**']\n        steps:\n          \
         - run: ./build.sh\n"
    )
}

const PLANNER: &str = "    skip: planner\n";

/// The replay of three commits: everything runs; e2e changes; nothing changes.
fn replay(config: &str, format: &str) -> String {
    let repo = FixtureRepo::new();
    repo.write("cigen.yml", config)
        .write("tests/run.sh", "t")
        .write("e2e/run.sh", "e")
        .write("frontend/app.js", "f")
        .write("build.sh", "b");
    repo.commit_at("c1", START);
    repo.write("e2e/run.sh", "e2");
    repo.commit_at("c2: e2e changed", START + DAY);
    repo.write("README.md", "r");
    repo.commit_at("c3: nothing changed", START + 2 * DAY);
    let output = support::cigen()
        .args(["replay", "--last", "3", "--format", format])
        .current_dir(repo.path())
        .output()
        .expect("run cigen replay");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn job(report: &Value, job: &str) -> (u64, u64, Value, Value) {
    let job = &report["jobs"][job];
    (
        job["ran"].as_u64().unwrap(),
        job["skipped"].as_u64().unwrap(),
        job["ran_for"].clone(),
        job["skipped_while"].clone(),
    )
}

fn json(config: &str) -> Value {
    serde_json::from_str(&replay(config, "json")).unwrap()
}

#[test]
fn under_the_planner_a_passed_job_runs_with_a_job_that_needs_it() {
    let report = json(&config(PLANNER, "        needs: [e2e, shard]\n"));
    // c2: e2e runs, so build (whose hash covers e2e's) runs, and so does shard, which it needs.
    assert_eq!(
        job(&report, "shard"),
        (2, 1, serde_json::json!(["build"]), Value::Null)
    );
    assert_eq!(job(&report, "build").0, 2);
}

#[test]
fn a_job_in_a_running_jobs_after_skips() {
    let config = config(PLANNER, "        needs: [e2e]\n        after: [shard]\n");
    let report = json(&config);
    assert_eq!(
        job(&report, "shard"),
        (1, 2, Value::Null, serde_json::json!(["build"]))
    );
    assert_eq!(job(&report, "build").0, 2);
    // e2e ran each time for its own change, never for build.
    assert_eq!(job(&report, "e2e"), (2, 1, Value::Null, Value::Null));
    let text = replay(&config, "text");
    assert!(
        text.contains(
            "skipped while `build` ran: it's in their `after`, and they consume nothing from it"
        ),
        "{text}"
    );
}

#[test]
fn without_the_planner_a_passed_job_skips_whatever_needs_it() {
    let report = json(&config("", "        needs: [e2e, shard]\n"));
    assert_eq!(job(&report, "shard"), (1, 2, Value::Null, Value::Null));
}
