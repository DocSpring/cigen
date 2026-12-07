//! The planner failing never fails `cigen_gate`. GitHub's `failure()` and `success()` read every
//! job a job depends on, directly or not, the planner included: when it crashes, a job after a
//! planned one whose `if` GitHub reads as written (`!failure()`, `!cancelled() && success()`)
//! skips, and the planner's own result explains that skip.

use crate::support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{break_planner, green, run};
use support::skip::{push, simulator};

/// `lint` is planned; `jobs` follow it.
fn crashed(jobs: &str) -> RunReport {
    crashed_with("", jobs, None)
}

/// The planner crashes, and `skips` (a job) gets `if: false`, as a condition gone wrong would;
/// `workflow` is the workflow's own `github:` block.
fn crashed_with(workflow: &str, jobs: &str, skips: Option<&str>) -> RunReport {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n{workflow}    jobs:\n      \
             lint:\n        inputs: ['src/**']\n        steps:\n          \
             - run: {{ name: Lint, command: sh src/lint.sh }}\n{jobs}"
        ),
    )
    .write("src/lint.sh", "echo lint\n")
    .generate();
    let mut sim: Simulator = simulator(&repo);
    green(&run(&mut sim, &push(&repo.commit("initial"))));
    let mut sha = break_planner(
        &repo,
        "        cigen plan --github-hashes",
        "        exit 3\n        cigen plan --github-hashes",
    );
    if let Some(job) = skips {
        let header = format!("  {job}:\n");
        sha = break_planner(
            &repo,
            &header,
            &format!("{header}    if: ${{{{ false }}}}\n"),
        );
    }
    let run = run(&mut sim, &push(&sha));
    assert_eq!(run.job("cigen_plan").result, Outcome::Failure, "{run}");
    run
}

fn after_lint(name: &str, condition: Option<&str>) -> String {
    let condition = condition.map_or(String::new(), |condition| {
        format!("        github:\n          if: {condition}\n")
    });
    format!(
        "      {name}:\n        needs: [lint]\n{condition}        steps:\n          \
         - run: {{ name: {name}, command: echo {name} }}\n"
    )
}

#[test]
fn a_job_that_reads_the_failed_planner_skips_without_failing_the_gate() {
    let run = crashed(&format!(
        "{}{}",
        after_lint("cleanup", Some("'!failure()'")),
        after_lint("report", Some("'!cancelled() && success()'")),
    ));
    assert_eq!(run.job("lint").result, Outcome::Success, "{run}");
    for job in ["cleanup", "report"] {
        assert_eq!(run.job(job).result, Outcome::Skipped, "{job}\n{run}");
    }
    green(&run);
}

/// The control: a plain job after lint runs, and the gate passes.
#[test]
fn a_plain_job_after_a_planned_one_runs_when_the_planner_fails() {
    let run = crashed(&after_lint("after", None));
    assert_eq!(run.job("after").result, Outcome::Success, "{run}");
    green(&run);
}

/// The reviewer's R7: the workflow's own `env:` names a plan for `c`, which the planner leaves
/// out and which has no planned job before it. A failed planner still explains nothing for it:
/// only the generated command says which jobs are planned.
#[test]
fn a_workflow_env_never_marks_a_job_planned() {
    let run = crashed_with(
        "    github:\n      env:\n        CIGEN_GATE_PLAN_1: run\n        CIGEN_GATE_PLAN_2: run\n",
        "      other:\n        steps:\n          - run: { name: Other, command: echo other }\n      \
         c:\n        needs: [other]\n        steps:\n          - run: { name: C, command: echo c }\n",
        Some("c"),
    );
    assert_eq!(run.job("c").result, Outcome::Skipped, "{run}");
    assert_eq!(run.job("cigen_gate").result, Outcome::Failure, "{run}");
}
