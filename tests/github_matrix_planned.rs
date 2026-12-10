//! A job that runs GitHub's own matrix, planned (`skip: planner`) as one unit, end to end in
//! mockci. The planner looks up one pass for the whole matrix, under the job's hash without an
//! entry (which covers its `strategy` block as written and the jobs it needs), and the gate
//! records it only when the job succeeded, so only when every entry did. When the plan runs the
//! job, each entry still checks its own pass and skips its steps if it has one.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{SKIP_STEP, TEST_STEP, push, simulator};

fn config(shards: &str) -> String {
    config_with(shards, "")
}

/// The config, with `strategy` (keys indented under `strategy:`) besides the matrix.
fn config_with(shards: &str, strategy: &str) -> String {
    format!(
        "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
         tests:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        \
         github:\n          strategy:\n{strategy}            matrix:\n              shard: [{shards}]\n        \
         steps:\n          - run: {{ name: {TEST_STEP}, command: 'sh src/check.sh ${{{{ matrix.shard }}}}' }}\n      \
         report:\n        image: ubuntu-latest\n        needs: [tests]\n        inputs: ['report/**']\n        \
         steps:\n          - run: {{ name: Report, command: sh report/report.sh }}\n"
    )
}

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &config("a, b, c"))
        // Fails the shard the runner names, which isn't an input: a flaky entry.
        .write(
            "src/check.sh",
            "if [ \"$1\" = \"${FAIL_SHARD:-}\" ]; then echo \"shard $1 fails\"; exit 1; fi\necho \"shard $1 passes\"\n",
        )
        .write("report/report.sh", "echo report\n")
        .write("README.md", "first\n")
        .generate();
    repo
}

const RAN: &str = "ran";
const SKIPPED: &str = "skipped its steps";
const NEVER_STARTED: &str = "never started";

/// The matrix job as the run left it: `None` when the plan skipped it (no runner at all), else
/// each entry's result, and whether it ran its tests or skipped them on its own pass.
fn tests(run: &RunReport, shards: &[&str]) -> Option<Vec<(Outcome, &'static str)>> {
    let job = run.job("tests");
    if job.result == Outcome::Skipped {
        assert!(
            job.entries.is_empty(),
            "a skipped matrix got entries\n{run}"
        );
        return None;
    }
    Some(
        shards
            .iter()
            .map(|shard| {
                let entry = job.entry(&format!("tests ({shard})"));
                if entry.result == Outcome::Success {
                    assert_ne!(entry.ran(TEST_STEP), entry.ran(SKIP_STEP), "{run}");
                }
                let ran = if entry.steps.is_empty() {
                    NEVER_STARTED
                } else if entry.ran(TEST_STEP) {
                    RAN
                } else {
                    SKIPPED
                };
                (entry.result, ran)
            })
            .collect(),
    )
}

fn gate(run: &RunReport) -> Outcome {
    run.job("cigen_gate").result
}

fn report_ran(run: &RunReport) -> bool {
    run.job("report").result != Outcome::Skipped
}

fn with<'a>(sim: &'a mut Simulator, fail: &str) -> &'a mut Simulator {
    sim.runner_env("FAIL_SHARD", fail);
    sim
}

#[test]
fn the_plan_skips_the_whole_matrix_on_its_unit_pass() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    const ABC: [&str; 3] = ["a", "b", "c"];
    let ok = (Outcome::Success, RAN);
    let skipped = (Outcome::Success, SKIPPED);

    let first = run(with(&mut sim, ""), &push(&sha));
    green(&first);
    assert_eq!(tests(&first, &ABC), Some(vec![ok, ok, ok]));

    // The gate recorded the unit: the plan skips the job and the job that needs it.
    let again = run(&mut sim, &push(&sha));
    green(&again);
    assert_eq!(tests(&again, &ABC), None, "{again}");
    assert!(!report_ran(&again), "{again}");

    let readme = change(&repo, "README.md", "second\n");
    let run_readme = run(&mut sim, &push(&readme));
    assert_eq!(tests(&run_readme, &ABC), None, "{run_readme}");

    // A job that needs the matrix runs, so the plan runs the matrix too: a skipped job leaves
    // no outputs or artifacts behind. Its entries then skip their steps on their own passes.
    let report = change(&repo, "report/report.sh", "echo report again\n");
    let run_report = run(&mut sim, &push(&report));
    assert!(report_ran(&run_report), "{run_report}");
    assert_eq!(
        tests(&run_report, &ABC),
        Some(vec![skipped, skipped, skipped]),
        "{run_report}"
    );

    // The entries share the job's inputs: changing one reruns every entry.
    let input = change(&repo, "src/check.sh", "echo \"shard $1 checked again\"\n");
    let run_input = run(&mut sim, &push(&input));
    assert_eq!(
        tests(&run_input, &ABC),
        Some(vec![ok, ok, ok]),
        "{run_input}"
    );
}

/// The `strategy` block is in the job's hash as written: a matrix that gains an entry, or an
/// `include` that changes a value, reruns the job, and every entry with it (each entry's hash
/// covers the job's).
#[test]
fn a_changed_matrix_reruns_every_entry() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let ok = (Outcome::Success, RAN);
    run(with(&mut sim, ""), &push(&sha));

    repo.write(".cigen/config.yml", &config("a, b, c, d"))
        .generate();
    let added = repo.commit("add an entry");
    let run_added = run(&mut sim, &push(&added));
    assert_eq!(
        tests(&run_added, &["a", "b", "c", "d"]),
        Some(vec![ok, ok, ok, ok]),
        "{run_added}"
    );

    let include = config("a, b, c, d").replace(
        "shard: [a, b, c, d]\n",
        "shard: [a, b, c, d]\n              include:\n                - { shard: a, extra: x }\n",
    );
    repo.write(".cigen/config.yml", &include).generate();
    let included = repo.commit("include a value");
    let run_included = run(&mut sim, &push(&included));
    let job = run_included.job("tests");
    assert_eq!(job.entries.len(), 4, "{run_included}");
    assert!(
        job.entries.iter().all(|entry| entry.ran(TEST_STEP)),
        "{run_included}"
    );
}

/// An entry that fails (here under fail-fast, which cancels the entries after it) fails the job,
/// so the gate records no unit pass and the next run's plan runs the job again. Its entries that
/// passed skip their steps on their own passes; the others run.
#[test]
fn a_failed_entry_records_no_unit_pass() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    const ABC: [&str; 3] = ["a", "b", "c"];

    let failed = run(with(&mut sim, "b"), &push(&sha));
    assert_eq!(run_result(&failed), Outcome::Failure, "{failed}");
    assert_eq!(gate(&failed), Outcome::Failure, "{failed}");
    assert_eq!(
        tests(&failed, &ABC),
        Some(vec![
            (Outcome::Success, RAN),
            (Outcome::Failure, RAN),
            (Outcome::Cancelled, NEVER_STARTED)
        ])
    );

    // No unit pass: the plan runs the job. mockci let `a` finish before `b` failed, so `a`
    // skips on its own pass (GitHub would have cancelled `a` too, and it would run here).
    let rerun = run(with(&mut sim, ""), &push(&sha));
    assert_eq!(gate(&rerun), Outcome::Success, "{rerun}");
    assert_eq!(
        tests(&rerun, &ABC),
        Some(vec![
            (Outcome::Success, SKIPPED),
            (Outcome::Success, RAN),
            (Outcome::Success, RAN)
        ]),
        "{rerun}"
    );

    // Now every entry passed, and the gate recorded the unit.
    let third = run(&mut sim, &push(&sha));
    assert_eq!(tests(&third, &ABC), None, "{third}");
}

fn run_result(run: &RunReport) -> Outcome {
    run.job("tests").result
}

/// Without fail-fast, the entries after a failure still run and pass, so the job's merged
/// outputs say `cigen_passed` (an entry's output counts whatever the others did: probe run
/// 47849113096). A failed entry makes the job's result `failure`, and each record step's own
/// condition needs it to be `success`: that alone keeps the unit out, since the gate's "Check the
/// jobs' results" step runs after its record steps. Here `report`, which has no pass, would
/// force the job to run next time anyway; `tests/github_matrix_planned_alone.rs` has no
/// dependant, so its tests fail without that condition.
#[test]
fn a_failed_entry_without_fail_fast_records_no_unit_pass() {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &config_with("a, b, c", "            fail-fast: false\n"),
    )
    .write(
        "src/check.sh",
        "if [ \"$1\" = \"${FAIL_SHARD:-}\" ]; then echo \"shard $1 fails\"; exit 1; fi\necho \"shard $1 passes\"\n",
    )
    .write("report/report.sh", "echo report\n")
    .generate();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    const ABC: [&str; 3] = ["a", "b", "c"];

    let failed = run(with(&mut sim, "b"), &push(&sha));
    assert_eq!(run_result(&failed), Outcome::Failure, "{failed}");
    assert_eq!(
        failed
            .job("tests")
            .outputs
            .get("cigen_passed")
            .map(String::as_str),
        Some("true"),
        "{failed}"
    );
    assert_eq!(
        tests(&failed, &ABC),
        Some(vec![
            (Outcome::Success, RAN),
            (Outcome::Failure, RAN),
            (Outcome::Success, RAN)
        ])
    );

    let rerun = run(with(&mut sim, ""), &push(&sha));
    assert_eq!(
        tests(&rerun, &ABC),
        Some(vec![
            (Outcome::Success, SKIPPED),
            (Outcome::Success, RAN),
            (Outcome::Success, SKIPPED)
        ]),
        "{rerun}"
    );
}

/// The planner leaves out a matrix whose success or entries it can't vouch for: from an
/// expression (its entries aren't known when it hashes, nor hashed), with `continue-on-error`
/// (the job succeeds with a failed entry) or a runner that reads the matrix. Each always runs,
/// its entries checking their own passes.
#[test]
fn matrices_the_planner_cant_vouch_for_are_left_out() {
    for (what, tests) in [
        (
            "an expression",
            "        needs: [gen]\n        github:\n          strategy:\n            matrix: ${{ fromJSON(needs.gen.outputs.matrix) }}\n",
        ),
        (
            "continue-on-error",
            "        github:\n          continue-on-error: true\n          strategy:\n            matrix:\n              shard: [a, b]\n",
        ),
        (
            "a runner from the matrix",
            "        github:\n          runs-on: ${{ matrix.os }}\n          strategy:\n            matrix:\n              os: [ubuntu-latest, ubuntu-24.04]\n",
        ),
    ] {
        let repo = FixtureRepo::new();
        repo.write(
            ".cigen/config.yml",
            &format!(
                "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
                 gen:\n        image: ubuntu-latest\n        inputs: ['gen/**']\n        \
                 steps:\n          - run: {{ name: Generate, command: sh gen/gen.sh }}\n      \
                 tests:\n        image: ubuntu-latest\n        inputs: ['src/**']\n{tests}        \
                 steps:\n          - run: {{ name: {TEST_STEP}, command: sh src/check.sh }}\n"
            ),
        )
        .write("gen/gen.sh", "echo gen\n")
        .write("src/check.sh", "echo checked\n")
        .generate();
        let workflow = std::fs::read_to_string(repo.path().join(support::skip::WORKFLOW)).unwrap();
        assert!(
            !workflow.contains("plan_tests:")
                && (workflow.contains("--always 'tests=")
                    || workflow.contains("--always \"tests=")),
            "a matrix with {what} was planned:\n{workflow}"
        );
        assert!(
            workflow.contains("--matrix \"$CIGEN_MATRIX\""),
            "a matrix with {what} lost its entries' own passes:\n{workflow}"
        );
    }
}
