//! A planned GitHub matrix job that no other job needs: nothing downstream forces it to run
//! again, so after a failed entry only the gate's record condition stands between the failure
//! and a unit pass that would plan-skip the job next time, still failing. The entries' merged
//! `cigen_passed` is `true` whenever any entry passed (an entry's output survives the others':
//! probe run 47849113096), and the gate's "Check the jobs' results" step runs after its record
//! steps, so the job's own result (`needs.tests.result == 'success'`) is what keeps it out.

mod support;

use cigen_mockci::{Outcome, RunReport, Simulator};
use support::fixture_repo::FixtureRepo;
use support::planner::run;
use support::skip::{TEST_STEP, push, simulator};

/// One planned matrix job, `strategy` (keys indented under `strategy:`) beside its matrix.
fn fixture(strategy: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             tests:\n        image: ubuntu-latest\n        inputs: ['src/**']\n        \
             github:\n          strategy:\n{strategy}            matrix:\n              \
             shard: [a, b, c]\n        steps:\n          - run: {{ name: {TEST_STEP}, \
             command: 'sh src/check.sh ${{{{ matrix.shard }}}}' }}\n"
        ),
    )
    // Fails the shard the runner names, which isn't an input: a flaky entry.
    .write(
        "src/check.sh",
        "if [ \"$1\" = \"${FAIL_SHARD:-}\" ]; then echo \"shard $1 fails\"; exit 1; fi\necho \"shard $1 passes\"\n",
    )
    .generate();
    repo
}

fn with<'a>(sim: &'a mut Simulator, fail: &str) -> &'a mut Simulator {
    sim.runner_env("FAIL_SHARD", fail);
    sim
}

fn entries(run: &RunReport) -> Vec<Outcome> {
    let job = run.job("tests");
    ["a", "b", "c"]
        .iter()
        .map(|shard| job.entry(&format!("tests ({shard})")).result)
        .collect()
}

/// Each way an entry can fail while another passes: the failed run records no unit pass, and
/// the next run of the same commit, the entry still failing, runs the job again.
#[test]
fn a_failed_entry_records_no_unit_pass_without_a_dependant() {
    use Outcome::{Cancelled, Failure, Success};
    for (what, strategy, fail, expected) in [
        (
            "fail-fast off, b fails",
            "            fail-fast: false\n",
            "b",
            [Success, Failure, Success],
        ),
        (
            "fail-fast on, b fails and c is cancelled",
            "",
            "b",
            [Success, Failure, Cancelled],
        ),
        (
            "max-parallel 1, the last entry fails",
            "            fail-fast: false\n            max-parallel: 1\n",
            "c",
            [Success, Success, Failure],
        ),
    ] {
        let repo = fixture(strategy);
        let sha = repo.commit("initial");
        let mut sim = simulator(&repo);

        let failed = run(with(&mut sim, fail), &push(&sha));
        assert_eq!(entries(&failed), expected, "{what}\n{failed}");
        assert_eq!(failed.job("tests").result, Failure, "{what}\n{failed}");
        // What made the mutations survive: the merged marker says the job passed.
        assert_eq!(
            failed
                .job("tests")
                .outputs
                .get("cigen_passed")
                .map(String::as_str),
            Some("true"),
            "{what}\n{failed}"
        );
        assert!(
            !failed.job("cigen_gate").ran("Record tests"),
            "{what}: the gate recorded a failed matrix\n{failed}"
        );
        assert_eq!(failed.job("cigen_gate").result, Failure, "{what}\n{failed}");

        let next = run(with(&mut sim, fail), &push(&sha));
        assert_ne!(
            next.job("tests").result,
            Outcome::Skipped,
            "{what}: a false skip\n{next}"
        );
        assert_eq!(next.job("tests").result, Failure, "{what}\n{next}");
    }
}

/// The other side: when every entry passed, the gate records the unit and the next run
/// plan-skips the job, so the test above fails for the right reason.
#[test]
fn every_entry_passing_records_the_unit() {
    let repo = fixture("            fail-fast: false\n");
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);
    let first = run(with(&mut sim, ""), &push(&sha));
    assert!(first.job("cigen_gate").ran("Record tests"), "{first}");
    let next = run(&mut sim, &push(&sha));
    assert_eq!(next.job("tests").result, Outcome::Skipped, "{next}");
}
