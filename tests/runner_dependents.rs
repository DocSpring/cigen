//! #1019: a runner that reads `needs`, `strategy` or `matrix` can be evaluated only in its own
//! job. The job publishes what it resolved to (`cigen_runs_on_<n>`), and every job whose hash
//! covers it reads the value from a direct need, through its hash step's `env:`, and publishes
//! it again, so jobs that need it directly or through others rerun when it moves. An empty
//! value runs the job. The planner can't know the value, so it leaves those jobs out.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::plan_reasons::reason_of;
use support::skip::{SKIP_STEP, WORKFLOW, push, simulator};

/// `pick`, then `build` on a runner reading `needs.pick` (with `build_extra` added), then
/// `test` (with `test_extra`), then `report`, under `skip`.
fn repo(skip: &str, build_extra: &str, test_extra: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      \
             pick:\n        image: ubuntu-latest\n        inputs: ['pick/**']\n        \
             steps:\n          - run: {{ name: Pick, command: sh pick/pick.sh }}\n      \
             build:\n        image: ubuntu-latest\n        needs: [pick]\n        inputs: ['src/**']\n        \
             github:\n          runs-on: \"${{{{ needs.pick.result == 'success' && vars.RUNNER || 'ubuntu-latest' }}}}\"\n{build_extra}        \
             steps:\n          - run: {{ name: Build, command: sh src/build.sh }}\n      \
             test:\n        image: ubuntu-latest\n        needs: [build]\n        inputs: ['tests/**']\n{test_extra}        \
             steps:\n          - run: {{ name: Test, command: sh tests/test.sh }}\n      \
             report:\n        image: ubuntu-latest\n        needs: [test]\n        inputs: ['report/**']\n        \
             steps:\n          - run: {{ name: Report, command: sh report/report.sh }}\n"
        ),
    )
    .write("pick/pick.sh", "echo picking\n")
    .write("src/build.sh", "echo building\n")
    .write("tests/test.sh", "echo testing\n")
    .write("report/report.sh", "echo reporting\n")
    .generate();
    repo
}

/// Whether `job` did its work (`step`) in `run`: neither the plan nor its own skip step
/// skipped it.
fn did(run: &RunReport, job: &str, step: &str) -> bool {
    let report = run.job(job);
    report.result != Outcome::Skipped
        && report.ran(step)
        && !report
            .steps
            .iter()
            .any(|s| s.name == SKIP_STEP && s.outcome == Outcome::Success)
}

fn worked(run: &RunReport) -> Vec<bool> {
    [("build", "Build"), ("test", "Test"), ("report", "Report")]
        .iter()
        .map(|(job, step)| did(run, job, step))
        .collect()
}

/// Two runs on 22.04 (the second skips everything), then 24.04: `build`, `test` (which needs it)
/// and `report` (through `test`) all rerun.
fn moves(repo: &FixtureRepo) {
    let mut sim = simulator(repo);
    sim.var("RUNNER", "ubuntu-22.04");
    let sha = repo.commit("initial");
    let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(worked(&run), [true, true, true], "{run}");
    let again = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(worked(&again), [false, false, false], "{again}");
    sim.var("RUNNER", "ubuntu-24.04");
    let moved = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(worked(&moved), [true, true, true], "{moved}");
    let settled = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
    assert_eq!(worked(&settled), [false, false, false], "{settled}");
}

#[test]
fn jobs_that_need_a_runner_reading_needs_rerun_when_it_moves() {
    moves(&repo("", "", ""));
}

/// Under the planner: the jobs that need `build` are left out, and `cigen plan` names `build`
/// and its runner; they rerun when it moves.
#[test]
fn the_planner_leaves_out_the_jobs_that_need_such_a_runner() {
    let repo = repo("    skip: planner\n", "", "");
    for job in ["test", "report"] {
        let (verdict, reason) = reason_of(&repo, job);
        assert_eq!(verdict, "runs", "{job}: {reason}");
        assert!(reason.contains("`build` runs on"), "{job}: {reason}");
        assert!(reason.contains("needs.pick.result"), "{job}: {reason}");
        assert!(reason.contains("runner_platform"), "{job}: {reason}");
    }
    let (_, reason) = reason_of(&repo, "pick");
    assert!(!reason.contains("runs on"), "{reason}");
    moves(&repo);
}

/// `build` skipped by its own `if`: it publishes nothing, so `test`, which runs anyway, hashes
/// a value used once and never skips on a pass.
#[test]
fn an_empty_value_runs_the_job() {
    let repo = repo(
        "",
        "          if: ${{ false }}\n",
        "        github:\n          if: ${{ !cancelled() }}\n",
    );
    let mut sim = simulator(&repo);
    sim.var("RUNNER", "ubuntu-22.04");
    let sha = repo.commit("initial");
    for _ in 0..2 {
        let run = sim.run(WORKFLOW, &push(&sha)).expect("run the workflow");
        assert_eq!(run.job("build").result, Outcome::Skipped, "{run}");
        assert!(did(&run, "test", "Test"), "{run}");
    }
}

/// Forwarded values reach the hash step only through `env:`, never inline in a `run:` script.
#[test]
fn forwarded_values_reach_the_hash_step_through_env_only() {
    let repo = repo("", "", "");
    let text = std::fs::read_to_string(repo.path().join(".github/workflows/ci.yml")).unwrap();
    let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
    for job in ["test", "report"] {
        let steps = workflow["jobs"][job]["steps"].as_sequence().unwrap();
        let mut forwarded = 0;
        for step in steps {
            if let Some(run) = step["run"].as_str() {
                assert!(!run.contains("cigen_runs_on"), "{run}");
                if run.contains("--runs-on") {
                    assert!(!run.contains("${{"), "{run}");
                }
            }
            if let Some(env) = step["env"].as_mapping() {
                forwarded += env
                    .values()
                    .filter(|value| {
                        value
                            .as_str()
                            .unwrap_or_default()
                            .contains("cigen_runs_on_0")
                    })
                    .count();
            }
        }
        assert!(forwarded > 0, "{job}: {text}");
    }
    // `test` publishes it again for `report`; nothing after `report` hashes, so it publishes
    // nothing.
    let output = workflow["jobs"]["test"]["outputs"]["cigen_runs_on_0"].as_str();
    assert!(
        output.is_some_and(|o| o.contains("outputs.cigen_runs_on_0")),
        "{text}"
    );
    assert!(
        workflow["jobs"]["report"]["outputs"]["cigen_runs_on_0"].is_null(),
        "{text}"
    );
}
