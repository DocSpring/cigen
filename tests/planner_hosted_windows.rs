//! A job on a GitHub-hosted Windows runner under `skip: planner`. The planner, on Linux, hashes
//! it with the runner's checkout settings (`cigen::hashing::HOSTED_WINDOWS_CHECKOUT`), so its
//! own run on mockci's Windows runner (`core.autocrlf=true`, as GitHub's images) hashes to the
//! plan's hash, and the plan skips it without a runner. A change that only shows in its blob or
//! its attributes runs it.

mod support;

use cigen_mockci::{Outcome, RunReport};
use support::fixture_repo::FixtureRepo;
use support::planner::{change, green, run};
use support::skip::{push, simulator};

fn fixture(runs_on: &str, steps: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(
        ".cigen/config.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    skip: planner\n    jobs:\n      \
             win:\n        image: {runs_on}\n        inputs: ['src/**']\n        steps:\n{steps}          \
             - run: {{ name: Test, command: sh src/test.sh, shell: bash }}\n"
        ),
    )
    .write("src/test.sh", "echo testing\n")
    .write("src/data.txt", "one\ntwo\n")
    .generate();
    repo
}

/// Whether the Windows job had a runner, and its test step ran.
fn tested(run: &RunReport) -> bool {
    let job = run.job("win");
    match job.result {
        Outcome::Skipped => {
            assert!(job.steps.is_empty(), "a skipped job got a runner\n{run}");
            false
        }
        _ => job.ran("Test"),
    }
}

/// Whether the Windows job had a runner at all.
fn started(run: &RunReport) -> bool {
    !run.job("win").steps.is_empty()
}

#[test]
fn the_planner_skips_a_hosted_windows_job_without_a_runner() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture("windows-latest", "");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let ran = run(&mut sim, &push(&first));
    // `green` fails on a hash that differs from the plan: the CRLF checkout hashed as planned.
    green(&ran);
    assert!(tested(&ran), "{ran}");

    let again = run(&mut sim, &push(&first));
    green(&again);
    assert!(!tested(&again), "{again}");

    let changed = change(&repo, "src/data.txt", "one\ntwo\nthree\n");
    let after = run(&mut sim, &push(&changed));
    green(&after);
    assert!(tested(&after), "{after}");
}

/// A file committed with CRLF checks out on Windows as the LF one did, but its blob differs:
/// the job runs, as a Linux job would.
#[test]
fn a_file_flipped_to_crlf_in_its_blob_runs_the_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture("windows-latest", "");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    green(&run(&mut sim, &push(&first)));
    let flipped = change(&repo, "src/data.txt", "one\r\ntwo\r\n");
    let ran = run(&mut sim, &push(&flipped));
    green(&ran);
    assert!(tested(&ran), "{ran}");
}

/// A `.gitattributes` change alone changes what the Windows checkout writes: the job runs.
#[test]
fn a_gitattributes_change_runs_the_job() {
    if support::case_folding::planned_skips_refused() {
        return;
    }
    let repo = fixture("windows-latest", "");
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    green(&run(&mut sim, &push(&first)));
    let attributes = change(&repo, ".gitattributes", "src/data.txt -text\n");
    let ran = run(&mut sim, &push(&attributes));
    green(&ran);
    assert!(tested(&ran), "{ran}");
}

/// A job that sets git's line endings itself checks out otherwise than the planner assumes, so
/// the planner leaves it out: it gets a runner on every push and checks its own pass.
#[test]
fn a_job_that_sets_autocrlf_itself_is_never_skipped_by_the_plan() {
    let steps = "          - run: { name: Line endings, command: git config --global core.autocrlf false, shell: bash }\n";
    let repo = fixture("windows-latest", steps);
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let ran = run(&mut sim, &push(&first));
    assert!(tested(&ran), "{ran}");
    let again = run(&mut sim, &push(&first));
    assert!(started(&again), "the plan must not skip it\n{again}");
}

/// A self-hosted Windows runner's git config is its owner's: the planner leaves the job out,
/// and it gets a runner on every push.
#[test]
fn a_self_hosted_windows_job_is_left_out_of_the_plan() {
    let repo = fixture(
        "windows-latest\n        github:\n          runs-on: [self-hosted, windows]",
        "",
    );
    let mut sim = simulator(&repo);
    let first = repo.commit("initial");
    let ran = run(&mut sim, &push(&first));
    assert!(tested(&ran), "{ran}");
    let again = run(&mut sim, &push(&first));
    assert!(started(&again), "the plan must not skip it\n{again}");
}
