//! A generated job with a background step and a named wait, run end to end in mockci, in both
//! skip modes: the wait brings in the background step's files, a rerun on the same commit skips
//! (its wait naming a step the skip left out does nothing), and a background failure fails the
//! job at the wait and records no pass, so the job runs again.

use crate::support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

/// A workflow `ci` whose job `test` starts `src/server.sh` in the background, waits for it by
/// id, then reads the file it writes. `skip` is the workflow's `skip:` line, if any.
fn repo(skip: &str, server: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        image: rust:latest\n        \
             inputs: ['src/**']\n        steps:\n          - name: Start server\n            id: server\n            \
             run: sh src/server.sh\n            background: true\n          - name: Wait for the server\n            \
             wait: server\n          - run: {{ name: {TEST_STEP}, command: cat ready.txt }}\n"
        ),
    )
    .write("src/server.sh", server)
    .generate();
    repo
}

const SERVER: &str = "echo ready > ready.txt\n";
const FAILING_SERVER: &str = "echo starting\nexit 1\n";

const IN_JOB: &str = "    skip: in_job\n";
const PLANNER: &str = "    skip: planner\n";

/// Whether `job` has a step named `name` that ran (a planned job has no skip step of its own).
fn ran(job: &cigen_mockci::JobReport, name: &str) -> bool {
    job.steps
        .iter()
        .any(|step| step.name == name && step.outcome != Outcome::Skipped)
}

/// Whether job `test` did its work: true when it ran its tests, false when it skipped (on its
/// own skip step, or with no runner under the planner). Fails if it didn't pass.
fn tests_ran(run: &RunReport) -> bool {
    let job = run.job("test");
    match job.result {
        Outcome::Success => {
            assert_ne!(ran(job, TEST_STEP), ran(job, SKIP_STEP), "{run}");
            ran(job, TEST_STEP)
        }
        Outcome::Skipped => {
            assert!(job.steps.is_empty(), "a skipped job got a runner\n{run}");
            false
        }
        other => panic!("job `test` ended {other:?}\n{run}"),
    }
}

#[test]
fn a_job_with_a_background_step_runs_waits_and_skips_on_a_rerun() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    for skip in [IN_JOB, PLANNER] {
        let repo = repo(skip, SERVER);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&first), "{skip}{first}");
        // The wait brought in the file the background step wrote.
        assert!(
            first.job("test").step(TEST_STEP).log.contains("ready"),
            "{skip}{first}"
        );
        assert_eq!(
            first.job("test").step("Wait for the server").conclusion,
            Outcome::Success,
            "{skip}{first}"
        );

        let again = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(!tests_ran(&again), "{skip}{again}");

        repo.write("src/server.sh", "echo ready > ready.txt\necho started\n");
        let sha = repo.commit("change the server");
        let changed = sim.run(WORKFLOW, &push(&sha)).unwrap();
        assert!(tests_ran(&changed), "{skip}{changed}");
    }
}

#[test]
fn a_background_failure_fails_the_job_at_its_wait_and_records_no_pass() {
    for skip in [IN_JOB, PLANNER] {
        let repo = repo(skip, FAILING_SERVER);
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        for attempt in ["first", "again"] {
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            let job = run.job("test");
            assert_eq!(job.result, Outcome::Failure, "{skip}{attempt}\n{run}");
            assert_eq!(
                job.step("Wait for the server").conclusion,
                Outcome::Failure,
                "{skip}{attempt}\n{run}"
            );
            assert!(!ran(job, TEST_STEP), "{skip}{attempt}\n{run}");
            assert!(!ran(job, SKIP_STEP), "{skip}{attempt}\n{run}");
        }
    }
}

/// A background step no step waits for: only the `wait-all:` cigen puts before the pass is
/// recorded keeps its failure from recording one, so the job fails, and runs again.
#[test]
fn an_unwaited_background_failure_records_no_pass() {
    for skip in [IN_JOB, PLANNER] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n{skip}    jobs:\n      test:\n        image: rust:latest\n        \
                 inputs: ['src/**']\n        steps:\n          - name: Lint\n            id: lint\n            \
                 run: sh src/lint.sh\n            background: true\n          - run: {{ name: {TEST_STEP}, command: echo ok }}\n"
            ),
        )
        .write("src/lint.sh", "exit 1\n")
        .generate();
        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        for attempt in ["first", "again"] {
            let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
            let job = run.job("test");
            assert_eq!(job.result, Outcome::Failure, "{skip}{attempt}\n{run}");
            assert!(ran(job, TEST_STEP), "{skip}{attempt}: a false skip\n{run}");
            assert_eq!(
                job.step("Lint").conclusion,
                Outcome::Failure,
                "{skip}{attempt}\n{run}"
            );
        }
    }
}
