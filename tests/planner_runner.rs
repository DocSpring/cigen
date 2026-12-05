//! `planner: { runs_on }` end to end in mockci: the planner and the gate run on the runner the
//! config names, and plan as on `ubuntu-latest`. A planner whose runner sees the files
//! differently can't skip a job on a pass it never recorded: the job hashes itself again and
//! records under its own hash, so a plan that differs from it only makes the job run.

mod support;

use support::planner::{PLANNED, break_planner, fixture_with_top, green, ran, run};
use support::skip::{WORKFLOW, push, simulator};

/// Job `id`'s `runs-on` in the generated workflow.
fn runs_on(workflow: &serde_yaml::Value, id: &str) -> serde_yaml::Value {
    workflow["jobs"][id]["runs-on"].clone()
}

const LABEL: &str = "planner:\n  runs_on: blacksmith-4vcpu-ubuntu-2404\n";
const LABELS: &str = "planner:\n  runs_on: [self-hosted, linux]\n";

#[test]
fn the_planner_and_the_gate_run_on_the_configured_runner_and_plan_as_usual() {
    let labels = serde_yaml::from_str::<serde_yaml::Value>("[self-hosted, linux]").unwrap();
    for (top, expected) in [
        (
            LABEL,
            serde_yaml::Value::from("blacksmith-4vcpu-ubuntu-2404"),
        ),
        (LABELS, labels),
    ] {
        let repo = fixture_with_top(top, "", "", "");
        let text = std::fs::read_to_string(repo.path().join(WORKFLOW)).unwrap();
        let workflow: serde_yaml::Value = serde_yaml::from_str(&text).unwrap();
        for job in ["cigen_plan", "cigen_gate"] {
            assert_eq!(runs_on(&workflow, job), expected, "{job}: {top}\n{text}");
        }
        // The jobs keep their own runner.
        assert_eq!(runs_on(&workflow, "build"), "ubuntu-latest", "{text}");

        let mut sim = simulator(&repo);
        let sha = repo.commit("initial");
        let first = run(&mut sim, &push(&sha));
        green(&first);
        assert_eq!(ran(&first), PLANNED, "{top}{first}");
        let again = run(&mut sim, &push(&sha));
        green(&again);
        assert!(ran(&again).is_empty(), "{top}{again}");
    }
}

/// Stands in for a runner whose checkout gives a file different bytes (CRLF line endings): the
/// planner hashes `build` (and `test`, which needs it) differently from the jobs.
const DIFFERENT_CHECKOUT: &str = "    - name: A checkout that differs from the jobs'\n      \
    run: printf 'echo building\\r\\n' > src/build.sh\n    - name: Hash the planned jobs\n";

#[test]
fn a_plan_that_differs_from_the_jobs_own_hash_makes_them_run_every_time() {
    let repo = fixture_with_top(LABEL, "", "", "");
    let mut sim = simulator(&repo);
    let sha = break_planner(
        &repo,
        "    - name: Hash the planned jobs\n",
        DIFFERENT_CHECKOUT,
    );

    for attempt in ["first", "again"] {
        let report = run(&mut sim, &push(&sha));
        assert_eq!(
            report.job("cigen_gate").result,
            cigen_mockci::Outcome::Success,
            "{attempt}\n{report}"
        );
        // `docs` hashes nothing the planner saw differently: it passed, then skips.
        let expected: &[&str] = if attempt == "first" {
            &PLANNED
        } else {
            &["build", "test"]
        };
        assert_eq!(ran(&report), expected, "{attempt}\n{report}");
        // The job saw its hash differ from the plan, and said so.
        let build = report.job("build");
        assert!(
            build
                .steps
                .iter()
                .any(|step| step.log.contains("cigen hash differs from the plan")),
            "{attempt}\n{report}"
        );
    }
}
