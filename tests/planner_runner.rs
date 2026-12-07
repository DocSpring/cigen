//! `planner: { runs_on }` end to end in mockci: the planner and the gate run on the runner the
//! config names, and plan as on `ubuntu-latest`. A planner that sees more files or different
//! bytes than a job can't skip it on a pass it never recorded: the job hashes itself again and
//! records under its own hash, so a plan that differs from it only makes the job run. One that
//! sees fewer could skip a changed job, so a planner off Linux plans every job to run.

mod support;

use cigen_mockci::Outcome;
use support::case_folding;
use support::fixture_repo::FixtureRepo;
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
    if support::case_folding::planned_skips_refused() {
        return;
    }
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
/// planner hashes `build` (and `test`, which needs it) differently from the jobs. The checkout
/// is a real one (an `eol=crlf` attribute, then the file checked out again), so `git status`
/// sees it clean and the checkout guard (which a plain edit trips: `tests/checkout_guard.rs`)
/// lets it through, and the plans differ.
const DIFFERENT_CHECKOUT: &str = "    - name: A checkout that differs from the jobs'\n      \
    run: printf 'src/build.sh text eol=crlf\\n' >> .git/info/attributes && rm src/build.sh && git checkout -- src/build.sh\n    \
    - name: Hash the planned jobs\n";

#[test]
fn a_plan_that_differs_from_the_jobs_own_hash_makes_them_run_every_time() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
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

/// The planner's own runner, as generated with `LABEL`, and the same job moved to a macOS runner,
/// as a label that doesn't name its OS (`self-hosted`, a larger runner's own name) could.
const LINUX_PLANNER: &str = "  cigen_plan:\n    runs-on: blacksmith-4vcpu-ubuntu-2404\n";
const MACOS_PLANNER: &str = "  cigen_plan:\n    runs-on: macos-15\n";

/// A planner that finds itself on a runner that isn't Linux plans every job to run, and says why.
#[test]
fn a_planner_on_a_runner_that_isnt_linux_runs_every_job() {
    let repo = fixture_with_top(LABEL, "", "", "");
    let mut sim = simulator(&repo);
    let sha = break_planner(&repo, LINUX_PLANNER, MACOS_PLANNER);
    for attempt in ["first", "again"] {
        let report = run(&mut sim, &push(&sha));
        assert_eq!(ran(&report), PLANNED, "{attempt}\n{report}");
        assert_eq!(
            report.job("cigen_gate").result,
            Outcome::Success,
            "{attempt}\n{report}"
        );
        assert!(
            report
                .job("cigen_plan")
                .steps
                .iter()
                .any(|step| step.log.contains("the planner runs on macOS")),
            "{attempt}\n{report}"
        );
    }
}

/// What `git checkout` leaves on macOS's case-insensitive filesystem when two tracked paths differ
/// only in case: one file, the last checked out, so both paths read its bytes.
const CASE_INSENSITIVE_CHECKOUT: &str = "    - name: A case-insensitive checkout\n      \
    run: cp src/build.sh src/Build.sh\n    - name: Hash the planned jobs\n";

/// A planner that sees fewer files than the job could skip a job whose inputs changed: on macOS
/// `src/Build.sh` and `src/build.sh` check out as one file. The planner's refusal to plan off
/// Linux keeps the job running, so the broken file fails it and the gate.
#[test]
fn a_planner_that_sees_fewer_files_than_the_job_never_skips_it() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\n{LABEL}workflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             build:\n        image: rust:latest\n        inputs: ['src/**']\n        \
             steps:\n          - run: {{ name: Build, command: sh src/Build.sh }}\n"
        ),
    )
    .write("src/build.sh", "echo building\n")
    .write("src/Build.sh", "echo building\n")
    .generate();
    break_planner(&repo, LINUX_PLANNER, MACOS_PLANNER);
    let sha = break_planner(
        &repo,
        "    - name: Hash the planned jobs\n",
        CASE_INSENSITIVE_CHECKOUT,
    );
    let mut sim = simulator(&repo);
    let first = run(&mut sim, &push(&sha));
    assert_eq!(first.job("build").result, Outcome::Success, "{first}");
    assert_eq!(first.job("cigen_gate").result, Outcome::Success, "{first}");

    repo.write("src/Build.sh", "echo broken\nexit 1\n");
    let sha = repo.commit("break Build.sh");
    let second = run(&mut sim, &push(&sha));
    assert_eq!(second.job("build").result, Outcome::Failure, "{second}");
    assert_eq!(
        second.job("cigen_gate").result,
        Outcome::Failure,
        "{second}"
    );
}

/// In a workspace that folds case (a Mac's temp directory, a casefold directory on Linux), the
/// planner plans every job to run, and says why; on a case-sensitive one it skips as usual. So on
/// a Mac this test checks the guard where the other skip tests return early.
#[test]
fn a_planner_in_a_workspace_that_folds_case_runs_every_job() {
    let repo = fixture_with_top(LABEL, "", "", "");
    let mut sim = simulator(&repo);
    let sha = repo.commit("initial");
    let folds = case_folding::folds_case();
    for attempt in ["first", "again"] {
        let report = run(&mut sim, &push(&sha));
        if !folds {
            green(&report);
            let expected: &[&str] = if attempt == "first" { &PLANNED } else { &[] };
            assert_eq!(ran(&report), expected, "{attempt}\n{report}");
            continue;
        }
        // Every job runs, against a plan that names no pass, and the gate stays green.
        assert_eq!(ran(&report), PLANNED, "{attempt}\n{report}");
        assert_eq!(
            report.job("cigen_gate").result,
            Outcome::Success,
            "{attempt}\n{report}"
        );
        assert!(
            report
                .job("cigen_plan")
                .steps
                .iter()
                .any(|step| step.log.contains("case-insensitive filesystem")),
            "{attempt}\n{report}"
        );
    }
}
