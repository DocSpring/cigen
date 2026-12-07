//! A job that runs GitHub's own matrix (`github: { strategy: { matrix } }`), end to end in
//! mockci: each entry hashes with its entry (`cigen hash --matrix ${{ toJSON(matrix) }}`) and
//! skips its steps on its own pass. The entries share the job's inputs, so a change to any of
//! them reruns every entry; an entry that didn't pass runs again on its own while the others
//! skip.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::skip::{SKIP_STEP, TEST_STEP, WORKFLOW, push, simulator};

const SHARDS: [&str; 3] = ["a", "b", "c"];

fn fixture() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            "image: ubuntu-latest\ninputs: [\"src/**\"]\ngithub:\n  strategy:\n    matrix:\n      \
             shard: [a, b, c]\nsteps:\n  - name: Run tests\n    run: sh src/check.sh ${{ matrix.shard }}\n",
        )
        // Fails the shard the runner names, which isn't an input: a flaky entry.
        .write(
            "src/check.sh",
            "if [ \"$1\" = \"${FAIL_SHARD:-}\" ]; then echo \"shard $1 fails\"; exit 1; fi\necho \"shard $1 passes\"\n",
        )
        .write("README.md", "first\n")
        .generate();
    repo
}

/// Each entry's result, and whether it ran its tests (false: it skipped them on its pass).
fn entries(run: &RunReport) -> Vec<(Outcome, bool)> {
    let test = run.job("test");
    SHARDS
        .iter()
        .map(|shard| {
            let entry = test.entry(&format!("test ({shard})"));
            if entry.result == Outcome::Success {
                assert_ne!(entry.ran(TEST_STEP), entry.ran(SKIP_STEP), "{run}");
            }
            let ran = entry
                .steps
                .iter()
                .any(|step| step.name == TEST_STEP && step.outcome != Outcome::Skipped);
            (entry.result, ran)
        })
        .collect()
}

const RAN: (Outcome, bool) = (Outcome::Success, true);
const SKIPPED: (Outcome, bool) = (Outcome::Success, false);

#[test]
fn each_entry_skips_on_its_own_pass_and_reruns_when_an_input_changes() {
    let repo = fixture();
    let sha = repo.commit("initial");
    let mut sim = simulator(&repo);

    // `b` fails; fail-fast cancels `c`, which never started. mockci runs entries in order, so `a`
    // finished and recorded its pass first: the next run's skip of `a` depends on that. On GitHub
    // the failure cancelled `a` too (probe run 47849113096), so `a` would rerun there. That's the
    // safe direction: a pass is recorded only when the entry's steps succeeded.
    sim.runner_env("FAIL_SHARD", "b");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(run.job("test").result, Outcome::Failure, "{run}");
    assert_eq!(
        entries(&run),
        [RAN, (Outcome::Failure, true), (Outcome::Cancelled, false)]
    );

    // On the same commit, only the entries without a pass run: `a` skips on its own.
    sim.runner_env("FAIL_SHARD", "");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(entries(&run), [SKIPPED, RAN, RAN], "{run}");

    // A commit that changes nothing the job reads: every entry skips.
    repo.write("README.md", "second\n");
    let sha = repo.commit("a file no entry reads");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(entries(&run), [SKIPPED, SKIPPED, SKIPPED], "{run}");

    // The entries share the job's inputs: changing the script reruns every one.
    repo.write("src/check.sh", "echo \"shard $1 checked again\"\n");
    let sha = repo.commit("change the job's input");
    let run = sim.run(WORKFLOW, &push(&sha)).unwrap();
    assert_eq!(entries(&run), [RAN, RAN, RAN], "{run}");
}
